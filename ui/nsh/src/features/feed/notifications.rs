use super::*;
use crate::kit::{
    ScrollableTabs, TabItem,
    controls::{ButtonVariant, button, pill_button},
    focus::focus_card_chrome,
    navigation::{toolbar, toolbar_button},
};
use app_core::messages::{NoticeCursor, NoticeKind, Notification, UnreadCounts};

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
            total: computed(move || unread_total(counts.get())),
            request: Task::new(),
        };
        if shell.family == UiFamily::LargeScreen {
            effect(move || {
                let _ = shell.identity_epoch.get();
                badges.request.cancel();
                incoming.set(UnreadCounts::default());
                if lifecycle() == Lifecycle::Active {
                    badges.refresh(shell);
                }
            });
        }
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
    shell: Shell,
    rail: PageRail,
    badges: Badges,
    tab: Signal<usize>,
    rows: Signal<Vec<Notification>>,
    next: Stored<Option<NoticeCursor>>,
    state: Signal<State>,
    request: Task,
    focus: Signal<Focus>,
    list: ElementRef,
    account: Signal<bool>,
}

pub(super) fn page(b: Browser, close: impl Fn() + Copy + 'static) -> View {
    let shell = b.shell;
    let ctx = shell.ui_ctx;
    let p = Panel {
        shell,
        rail: PageRail::new(Some(b), Primary::Notifications, || false),
        badges: b.notices,
        tab: signal(0),
        rows: signal_with(Vec::new(), SignalEquals::Never),
        next: stored(None),
        state: signal(State::Loading),
        request: Task::new(),
        focus: signal(Focus::Tabs),
        list: element_ref(),
        account: signal(false),
    };
    effect(move || {
        let _ = shell.identity_epoch.get();
        untracked(move || p.load(false));
    });
    let back = move || {
        if !p.rail.key("back", false) {
            close();
        }
    };
    on_back_press(move || {
        if p.account.get_untracked() {
            return false;
        }
        back();
        true
    });
    on_host_event("giligili.key", move |event| {
        if p.account.get_untracked() || lifecycle() == Lifecycle::Background {
            return;
        }
        if let Some(key) = event.as_str() {
            shell.note_key_event(key);
            if key == "back" {
                back()
            } else {
                p.key(step_key(key, false), close)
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
                .accessibility_elements_hidden(move || p.account.get())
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
                    ScrollableTabs::new().view(
                        ctx,
                        move || {
                            NoticeKind::ALL
                                .into_iter()
                                .enumerate()
                                .map(|(i, kind)| {
                                    let tab = TabItem::new(kind.label())
                                        .with_test_id(format!("notifications-tab-{i}"));
                                    let count = p.badges.counts.get().for_notice(kind);
                                    if count == 0 {
                                        tab
                                    } else {
                                        tab.with_badge(count.to_string())
                                    }
                                })
                                .collect()
                        },
                        move || p.tab.get(),
                        move || p.focused(Focus::Tabs).then(|| p.tab.get()),
                        move |i| {
                            shell.note_touch_input();
                            p.select(i)
                        },
                    ),
                    toolbar_button(
                        ctx,
                        REFRESH,
                        "刷新通知",
                        move || p.focused(Focus::Refresh),
                        || false,
                        move || {
                            shell.note_touch_input();
                            p.refresh()
                        },
                    )
                    .test_id("notifications-refresh"),
                ))
                .child(
                    p.rail.body(
                        ctx,
                        view()
                            .flex_1()
                            .min_h_0()
                            .items_center()
                            .pr(move || px(ctx.get().overscan_padding().right))
                            .pb(move || px(ctx.get().overscan_padding().bottom))
                            .child(
                                view()
                                    .w_full()
                                    .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
                                    .flex_1()
                                    .min_h_0()
                                    .p(px(tokens::space::SM))
                                    .child(p.content()),
                            ),
                        move || p.account.get(),
                    ),
                ),
        )
        .child(when(p.account, move || {
            account::page(shell, Some(b), true, move || p.account.set(false))
        }))
}

impl Panel {
    fn focused(self, focus: Focus) -> bool {
        self.shell.keys.get() && !self.rail.focused() && self.focus.get() == focus
    }

    fn select(self, i: usize) {
        self.focus.set(Focus::Tabs);
        if self.tab.get_untracked() != i {
            self.tab.set(i);
            self.load(false);
        }
    }

    fn refresh(self) {
        self.badges.refresh(self.shell);
        self.load(false);
    }

    fn load(self, append: bool) {
        let kind = NoticeKind::ALL[self.tab.get_untracked()];
        if !append {
            self.rows.set(Vec::new());
            self.next.replace(None);
            self.focus.set(Focus::Tabs);
        }
        let cursor = self.next.get();
        self.state.set(State::Loading);
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| {
                let client = app
                    .selected_messages_client()?
                    .ok_or_else(|| RequestError::SignIn("请登录主账号".into()))?;
                client.notifications(kind, cursor.as_ref())
            },
            move |result| match result {
                Ok(page) => {
                    let start = self.rows.with_untracked(Vec::len);
                    self.next.replace(page.next);
                    self.rows.update(|rows| rows.extend(page.items));
                    self.state.set(State::Ready);
                    if append && self.rows.with_untracked(Vec::len) > start {
                        self.move_to(Focus::Row(start));
                    }
                }
                Err(error) if error.needs_sign_in() => {
                    self.rows.set(Vec::new());
                    self.next.replace(None);
                    self.state.set(State::Guest);
                }
                Err(error) => {
                    log::warn!("notifications {kind:?}: {}", error.diagnostic());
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
            (Focus::Back, "ok") => return close(),
            (Focus::Refresh, "ok") => return self.refresh(),
            (Focus::Tabs, "left") if i > 0 => return self.select(i - 1),
            (Focus::Tabs, "right") if i + 1 < NoticeKind::ALL.len() => return self.select(i + 1),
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
                    State::Loading => Notice::Loading.panel(ctx, "正在加载通知", None),
                    State::Guest if self.shell.secure_storage => {
                        Notice::SignIn.panel(ctx, "登录后查看通知", None).child(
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
                        )
                    }
                    State::Guest => Notice::SignIn.panel(ctx, "请先登录主账号", None),
                    State::Failed(message) => {
                        Notice::Error.action(ctx, message, "重试", focused, press)
                    }
                    State::Ready if self.next.get().is_some() => {
                        Notice::Empty.action(ctx, "本页暂无通知", "加载更多", focused, press)
                    }
                    State::Ready => Notice::Empty.panel(ctx, "暂无通知", None),
                })
            },
        )
        .otherwise(move || {
            view()
                .flex_1()
                .min_h_0()
                .child(
                    list(move || self.rows.with(Vec::len), move |at| self.row(at))
                        .element_ref(&self.list)
                        .flex_1()
                        .estimated_item_size(px(100.))
                        .row_gap(px(tokens::space::XS))
                        .on_scroll_drag_start(move |_: &Point<Points>| {
                            self.shell.note_touch_input()
                        }),
                )
                .child(dynamic(move || match self.state.get() {
                    State::Loading => Some(Notice::Loading.inline(ctx, "正在加载通知")),
                    State::Failed(message) => Some(
                        view()
                            .items_center()
                            .child(Notice::Error.inline(ctx, message))
                            .child(pill_button(ctx, None, "重试", focused, || false, press)),
                    ),
                    _ if self.has_action() => Some(view().items_center().child(pill_button(
                        ctx,
                        None,
                        "加载更多",
                        focused,
                        || false,
                        press,
                    ))),
                    _ => None,
                }))
        })
    }

    fn row(self, at: Position) -> View {
        let ctx = self.shell.ui_ctx;
        view().child(dynamic(move || {
            let n = list_item(self.rows, at)?;
            Some(notification_card(ctx, n, move || {
                self.focused(Focus::Row(at.index()))
            }))
        }))
    }
}

fn notification_card(
    ctx: Memo<UiContext>,
    n: Notification,
    focused: impl Fn() -> bool + Copy + 'static,
) -> View {
    let actor = n
        .actors
        .first()
        .map(|a| a.name.as_str())
        .unwrap_or_default();
    let heading = if actor.is_empty() {
        n.title.clone()
    } else if n.kind == NoticeKind::Like {
        format!("{actor} 赞了你")
    } else {
        actor.to_owned()
    };
    let scale = move || TypeScale::for_distance(ctx.get().distance);
    let card = view()
        .p(px(tokens::space::MD))
        .gap(px(tokens::space::XS))
        .child(
            view()
                .flex_row()
                .items_center()
                .child(
                    text(heading)
                        .flex_1()
                        .number_of_lines(1)
                        .text_size(move || px(scale().body))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens::INK),
                )
                .child(
                    text(n.timestamp)
                        .text_color(tokens::MUTED)
                        .text_size(move || px(scale().meta)),
                ),
        )
        .child(
            text(n.content)
                .text_size(move || px(scale().body))
                .text_color(tokens::INK),
        )
        .child(n.quoted_reply.map(|quote| {
            text(quote)
                .text_size(move || px(scale().label))
                .text_color(tokens::MUTED)
        }));
    focus_card_chrome(card, ctx, focused, tokens::radius::SM)
}

#[cfg(test)]
mod tests;
