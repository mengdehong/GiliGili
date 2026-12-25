use app_core::{accounts::Identity, list::HistoryKey};

use super::*;
use crate::{
    kit::focus::{focus_chrome, shows_focus},
    tokens::{self, ControlScale, TypeScale},
};

#[derive(Clone, Copy)]
enum Pending {
    Idle,
    Updating,
    Open(usize),
    Remove(usize),
    Queue(Option<usize>),
}

#[derive(Clone, PartialEq)]
struct Removal {
    identity: Identity,
    item: Option<(HistoryKey, String)>,
}

#[derive(Clone, Copy)]
pub(super) struct Manager {
    pub(super) identity: Stored<Option<Identity>>,
    pub(super) editing: Signal<bool>,
    pub(super) list_mode: Signal<bool>,
    removal: Signal<Option<Removal>>,
    approve: Signal<bool>,
    saving: Signal<bool>,
    failure: Signal<Option<String>>,
    write: Task,
    update: Task,
    pending: Stored<Pending>,
}

impl Manager {
    pub(super) fn new() -> Self {
        Self {
            identity: stored(None),
            editing: signal(false),
            list_mode: signal(false),
            removal: signal(None),
            approve: signal(false),
            saving: signal(false),
            failure: signal(None),
            write: Task::new(),
            update: Task::new(),
            pending: stored(Pending::Idle),
        }
    }

    pub(super) fn reset(self) {
        self.cancel_update();
        self.identity.replace(None);
        self.editing.set(false);
        self.removal.set(None);
        if self.saving.get_untracked() {
            self.write.cancel();
        }
        self.saving.set(false);
    }

    pub(super) fn cancel_update(self) {
        self.update.cancel();
        self.pending.replace(Pending::Idle);
    }

    pub(super) fn listen(self, browser: Browser) {
        let covered = stored(false);
        effect(move || {
            if browser.detail.current.with(Option::is_some) {
                covered.replace(true);
                self.cancel_update();
            } else if covered.replace(false) {
                untracked(|| self.reconcile(browser));
            }
        });
    }

    // Wait for the player's ordered save before reusing a local history
    // target. Refresh the resume link, badge and removal key as one card.
    fn reconcile(self, browser: Browser) {
        let Browse::History(keyword) = browser.route.get_untracked() else {
            return;
        };
        let Some(identity) = self.identity.get() else {
            return;
        };
        let Some(newest) = browser.rows.with(|rows| {
            rows.items
                .iter()
                .filter_map(|c| c.history_key.as_ref().map(|k| k.kid))
                .max()
        }) else {
            return;
        };
        let client = browser.shell.client.get();
        self.pending.replace(Pending::Updating);
        self.update.start(async move {
            let result =
                catalog::history_changes(&client, identity, keyword, newest, MAX_CARDS).await;
            let pending = self.pending.replace(Pending::Idle);
            if self.identity.get() != Some(identity) {
                return;
            }
            let Ok(mut changes) = result else {
                browser.notify("暂时无法更新观看进度，请刷新");
                return;
            };
            if !changes.is_empty() {
                let updated = browser.rows.with(|rows| {
                    let mut updated = false;
                    for card in &mut rows.items {
                        if let Some(update) = changes.take(card) {
                            *card = Rc::new(update);
                            updated = true;
                        }
                    }
                    updated
                });
                if updated {
                    browser.revision.update(|n| *n += 1);
                }
            }
            if browser.sheet.get_untracked().is_some()
                || browser.search.get_untracked()
                || self.confirming()
            {
                return;
            }
            match pending {
                Pending::Open(i) => browser.show(i),
                Pending::Remove(i) => browser.ask_remove(i),
                Pending::Queue(anchor) => browser.offer_queue(anchor),
                _ => {}
            }
        });
    }

    fn defer(self, action: Pending) -> bool {
        if matches!(self.pending.get(), Pending::Idle) {
            return false;
        }
        self.pending.replace(action);
        true
    }

    pub(super) fn opening(self, index: usize) -> bool {
        self.defer(Pending::Open(index))
    }

    pub(super) fn removing(self, index: usize) -> bool {
        self.defer(Pending::Remove(index))
    }

    pub(super) fn queuing(self, anchor: Option<usize>) -> bool {
        self.defer(Pending::Queue(anchor))
    }

    pub(super) fn confirming(self) -> bool {
        self.removal.with(Option::is_some)
    }

    pub(super) fn ask(self, card: Option<&Card>) {
        let Some(identity) = self.identity.get() else {
            return;
        };
        let item = if let Some(card) = card {
            let Some(key) = card.history_key.clone() else {
                return;
            };
            Some((key, card.display_title().into_owned()))
        } else {
            None
        };
        self.failure.set(None);
        self.approve.set(false);
        self.removal.set(Some(Removal { identity, item }));
    }

    pub(super) fn back(self) -> bool {
        if self.removal.with_untracked(Option::is_some) {
            if !self.saving.get_untracked() {
                self.removal.set(None);
            }
            true
        } else if self.editing.get_untracked() {
            self.editing.set(false);
            true
        } else {
            false
        }
    }

    pub(super) fn intercept(self, browser: Browser, key: &str) -> bool {
        if self.removal.with_untracked(Option::is_none) {
            return false;
        }
        if !self.saving.get_untracked() {
            match key {
                "ok" if self.approve.get_untracked() => self.commit(browser),
                "ok" => self.removal.set(None),
                "left" | "up" => self.approve.set(false),
                "right" | "down" => self.approve.set(true),
                _ => {}
            }
        }
        true
    }

    fn commit(self, browser: Browser) {
        if self.saving.get_untracked() {
            return;
        }
        let Some(Removal { identity, item }) = self.removal.get_untracked() else {
            return;
        };
        self.saving.set(true);
        self.failure.set(None);
        let client = browser.shell.client.get();
        self.write.start(async move {
            let key = item.map(|(key, _)| key);
            let result = client
                .write(move |app| {
                    mobile_client::history::delete(
                        app,
                        identity,
                        key.as_ref().map(std::slice::from_ref),
                    )
                })
                .await;
            self.saving.set(false);
            match result {
                Ok(()) => {
                    // Re-read the store. A different process or a resumed video
                    // can make the original recency key obsolete.
                    browser.reset();
                    browser.fetch(Load::Refresh);
                }
                Err(error) => {
                    self.failure.set(Some(describe(&error)));
                    self.approve.set(false);
                }
            }
        });
    }

    pub(super) fn dialog(self, browser: Browser) -> impl IntoElement {
        dynamic(move || {
            let removal = self.removal.get()?;
            let all = removal.item.is_none();
            let title = if all {
                "清空本机观看历史？"
            } else {
                "移除这条观看记录？"
            };
            let target = match removal.identity {
                Identity::Saved(_) => "当前历史账号",
                Identity::Guest => "游客",
            };
            let description = if all {
                format!(
                    "将移除{target}在本机的全部观看记录及续播进度。云端记录、离线文件和离线进度将保留。"
                )
            } else {
                format!(
                    "同时移除{target}在本机的这条续播进度。云端记录、离线文件和离线进度将保留。"
                )
            };
            let ctx = browser.shell.ui_ctx;
            let button = move |approve: bool| {
                let focused = move || browser.shell.keys.get() && self.approve.get() == approve;
                let caption = if !approve {
                    "取消"
                } else if all {
                    "清空"
                } else {
                    "移除"
                };
                let base = view()
                    .test_id(if approve {
                        "history-approve"
                    } else {
                        "history-cancel"
                    })
                    .role(AccessibilityRole::Button)
                    .label(caption)
                    .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                    .min_w(move || px(if ctx.get().is_tv() { 108. } else { 84. }))
                    .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
                    .items_center()
                    .justify_center()
                    .on_press(move || {
                        browser.shell.note_touch_input();
                        if approve {
                            self.commit(browser);
                        } else {
                            self.back();
                        }
                    })
                    .child(
                        text(caption)
                            .text_size(move || px(TypeScale::for_distance(ctx.get().distance).body))
                            .text_color(if approve {
                                tokens::status::DANGER
                            } else {
                                tokens::INK
                            })
                            .number_of_lines(1),
                    );
                focus_chrome(base, ctx, focused, || false, tokens::radius::MD)
            };
            Some(
                view()
                    .absolute()
                    .inset_0()
                    .p(px(tokens::space::LG))
                    .bg(rgb(tokens::player::SCRIM).opacity(0.68))
                    .items_center()
                    .justify_center()
                    .child(
                        view()
                            .test_id("history-confirm")
                            .w_full()
                            .max_w(px(470.))
                            .bg(tokens::POPOVER)
                            .border_1()
                            .border_color(tokens::hairline)
                            .rounded(px(tokens::radius::XL))
                            .p(px(tokens::space::LG))
                            .gap(px(tokens::space::MD))
                            .child(
                                text(title)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).section)
                                    })
                                    .text_color(tokens::INK)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(removal.item.map(|(_, name)| {
                                text(name)
                                    .text_size(move || {
                                        px(TypeScale::for_distance(ctx.get().distance).body)
                                    })
                                    .text_color(tokens::INK)
                                    .number_of_lines(2)
                            }))
                            .child(
                                text(move || {
                                    if self.saving.get() {
                                        "正在移除…".to_owned()
                                    } else {
                                        self.failure.get().unwrap_or_else(|| description.clone())
                                    }
                                })
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).meta)
                                })
                                .text_color(tokens::MUTED),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .justify_end()
                                    .gap(px(tokens::space::MD))
                                    .child(button(false))
                                    .child(button(true)),
                            ),
                    ),
            )
        })
    }
}
