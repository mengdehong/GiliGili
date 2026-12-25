use std::time::Duration;

use mobile_client::search::hints;

use super::*;
use crate::{
    kit::{
        controls::icon_button,
        focus::{focus_chrome, shows_focus},
    },
    tokens::{self, ControlScale, TypeScale},
};

#[derive(Clone, PartialEq, Eq, Default)]
pub(super) enum DirectoryState {
    #[default]
    Idle,
    Loading,
    Message(String),
}
#[derive(Clone, Copy)]
pub(super) struct Words {
    pub(super) tab: Signal<Tab>,
    suggestions: Signal<Vec<String>>,
    hot: Signal<Vec<String>>,
    discovery: Signal<Vec<String>>,
    pub(super) prompt: Signal<String>,
    pub(super) loading: Signal<bool>,
    pub(super) request: Task,
    pub(super) directory: [Task; 2],
    pub(super) states: [Signal<DirectoryState>; 2],
}

impl Words {
    pub(super) fn new() -> Self {
        Self {
            tab: signal(Tab::History),
            suggestions: signal(Vec::new()),
            hot: signal(Vec::new()),
            discovery: signal(Vec::new()),
            prompt: signal(String::new()),
            loading: signal(false),
            request: Task::new(),
            directory: [Task::new(), Task::new()],
            states: [signal(DirectoryState::Idle), signal(DirectoryState::Idle)],
        }
    }
}

impl Search {
    pub(super) fn rows(self, tab: Tab) -> Signal<Vec<String>> {
        match tab {
            Tab::History => self.history,
            Tab::Hot => self.words.hot,
            Tab::Discovery => self.words.discovery,
            Tab::Suggestions => self.words.suggestions,
        }
    }

    pub(super) fn edit(self, value: &str) {
        if self.term.with_untracked(|old| old == value) {
            return;
        }
        self.error.set(String::new());
        self.term.set(value.to_owned());
        if self.is_global() && self.words.tab.get_untracked() == Tab::Suggestions {
            self.focused.set(Item::Field);
            self.request_words(Tab::Suggestions);
        }
    }

    /// Switch the active Search modal tab.
    /// When `explicit` is false (e.g. TV left/right tab browsing), keep focus on
    /// the tab strip even when switching onto Suggestions with an empty term so
    /// horizontal traversal never gets yanked back to the text field.
    pub(super) fn change_tab(self, tab: Tab, explicit: bool) {
        if !self.is_global()
            || !self.visible(tab)
            || self.pending.get_untracked()
            || self.confirm.get_untracked()
        {
            return;
        }
        let already = self.words.tab.get_untracked() == tab;
        self.words.tab.set(tab);
        self.error.set(String::new());
        if explicit && tab == Tab::Suggestions && self.term.with_untracked(|s| s.trim().is_empty())
        {
            self.focus(Item::Field);
        } else {
            self.focus(Item::Switch(tab));
        }
        // Avoid cancelling an in-flight load for the same tab when TV users
        // press OK right after left/right already triggered the tab switch.
        if !(already && self.words.loading.get_untracked()) {
            self.request_words(tab);
        }
        if !self.is_large() && self.rows(tab).with_untracked(|r| !r.is_empty()) {
            self.list.scroll_to_index(0, Percentage(0.), px(0.), false);
        }
    }

    pub(super) fn request_words(self, tab: Tab) {
        let words = self.words;
        words.request.cancel();
        words.loading.set(false);
        words.prompt.set(String::new());
        if self.is_large() && matches!(tab, Tab::Hot | Tab::Discovery) {
            if self.rows(tab).with_untracked(Vec::is_empty) && !self.loading_directory(tab) {
                self.load_directory(tab);
            }
            return;
        }
        let Some(source) = tab.source() else { return };
        let rows = self.rows(tab);
        let mut term = String::new();
        if tab == Tab::Suggestions {
            rows.set(vec![]);
            term = self.term.get_untracked();
            if !hints::suggestible(&term) {
                words.prompt.set(
                    "输入 2 至 64 个字获取联想。关键词会发给哔哩哔哩，链接和编号除外。".into(),
                );
                return;
            }
        } else if rows.with_untracked(|r| !r.is_empty()) {
            return;
        }
        let shell = self.shell;
        let client = shell.client.get();
        let epoch = shell.identity_epoch.get_untracked();
        words.loading.set(true);
        words.request.start(async move {
            if tab == Tab::Suggestions {
                timer(Duration::from_millis(250)).await;
            }
            let valid = move || {
                shell.identity_epoch.get_untracked() == epoch
                    && words.tab.get_untracked() == tab
                    && lifecycle() != Lifecycle::Background
            };
            if !valid() {
                words.loading.set(false);
                return;
            }
            let result = client
                .read(Priority::Interactive, move |app| {
                    hints::load(app, source, &term)
                })
                .await;
            words.loading.set(false);
            if !valid() {
                return;
            }
            match result {
                Ok(items) if !items.is_empty() => rows.set(items),
                Ok(_) => words
                    .prompt
                    .set(format!("暂时没有{}词，选择栏目可重试。", tab.title())),
                Err(error) => words.prompt.set(describe(&error)),
            }
        });
    }

    pub(super) fn stop_words(self) {
        self.default_request.cancel();
        self.words.request.cancel();
        for task in self.words.directory {
            task.cancel();
        }
        for state in self.words.states {
            if state.get_untracked() == DirectoryState::Loading {
                state.set(DirectoryState::Message("点击重新加载".into()));
            }
        }
        if self.words.loading.get_untracked() {
            self.words.loading.set(false);
            self.words.prompt.set("选择上方栏目重新加载。".into());
        }
    }

    pub(super) fn prompt(self) -> View {
        let ctx = self.shell.ui_ctx;
        view()
            .flex_1()
            .justify_center()
            .px(px(tokens::space::MD))
            .child(
                text(move || {
                    if !self.is_global() {
                        if matches!(self.scope, Scope::Within(Area::Live, _)) {
                            "打开直播间".into()
                        } else if matches!(self.scope, Scope::Within(Area::Topics, _)) {
                            "留空返回话题广场。本机不保存搜索记录。".into()
                        } else {
                            "留空查看全部。列表内搜索不保存记录。".into()
                        }
                    } else if self.words.tab.get() == Tab::History {
                        if self.shell.preferences.with(|p| p.remember()) {
                            "暂无搜索记录".into()
                        } else {
                            "本机不保存记录，搜索和联想仍会联网。".into()
                        }
                    } else if self.words.loading.get() {
                        "正在加载…".into()
                    } else {
                        self.words.prompt.get()
                    }
                })
                .number_of_lines(3)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(tokens::MUTED),
            )
    }

    pub(super) fn tabs(self) -> View {
        let ctx = self.shell.ui_ctx;
        let current = self.words.tab;
        view()
            .flex_row()
            .items_center()
            .flex_none()
            .gap(px(tokens::space::XS))
            .h(move || px(ControlScale::for_distance(ctx.get().distance).tab_height))
            .children(self.tabs.get().into_iter().map(move |tab| {
                let focus = move || self.active(Item::Switch(tab));
                let selected = move || current.get() == tab;
                crate::kit::tabs::fixed_tab(self.shell, tab.title(), selected, focus, move || {
                    self.change_tab(tab, true)
                })
                .max_w(px(120.))
                .test_id(tab.id())
                .label(if tab == Tab::Suggestions {
                    "在线搜索联想"
                } else {
                    tab.title()
                })
            }))
            .child((self.shell.family == UiFamily::Phone).then(|| {
                crate::kit::tabs::fixed_tab(
                    self.shell,
                    "话题",
                    || false,
                    move || self.active(Item::Topics),
                    move || self.activate(Item::Topics),
                )
                .test_id("search-topics")
            }))
            .child(when(
                move || current.get() == Tab::History && self.history.with(|v| !v.is_empty()),
                move || {
                    view().flex_1().items_end().child(
                        icon_button(
                            ctx,
                            ERASE,
                            "清空搜索记录",
                            move || self.active(Item::Clear),
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.activate(Item::Clear);
                            },
                        )
                        .test_id("clear-searches"),
                    )
                },
            ))
    }

    pub(super) fn word_list(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let current = self.words.tab;
        let recent = move || current.get() == Tab::History;
        list(
            move || self.rows(current.get()).with(Vec::len),
            move |at| {
                let term = move || list_item(self.rows(current.get()), at).unwrap_or_default();
                let focused = move || self.active(Item::Row(at.index()));
                let row_btn = focus_chrome(
                    view()
                        .flex_row()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .items_center()
                        .gap(px(tokens::space::MD))
                        .px(px(tokens::space::MD))
                        .role(AccessibilityRole::Button)
                        .bind_test_id(move || format!("search-word-{}", at.index()))
                        .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
                        .label(term)
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.activate(Item::Row(at.index()));
                        })
                        .child(
                            when(
                                move || current.get() == Tab::Hot,
                                move || {
                                    text(move || format!("{:02}", at.index() + 1))
                                        .text_size(move || {
                                            px(TypeScale::for_distance(ctx.get().distance).label)
                                        })
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            (if at.index() < 3 {
                                                tokens::ACCENT
                                            } else {
                                                tokens::MUTED
                                            })
                                            .rgba()
                                        })
                                        .number_of_lines(1)
                                },
                            )
                            .otherwise(move || {
                                when(recent, || icon(HISTORY, 19., || tokens::MUTED.rgba()))
                                    .otherwise(|| icon(SEARCH, 19., || tokens::MUTED.rgba()))
                            }),
                        )
                        .child(
                            text(term)
                                .flex_1()
                                .min_w_0()
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).body)
                                })
                                .text_color(tokens::INK)
                                .number_of_lines(1),
                        ),
                    ctx,
                    focused,
                    || false,
                    tokens::radius::MD,
                );
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .h(move || px(ControlScale::for_distance(ctx.get().distance).button))
                    .child(row_btn)
                    .child(when(recent, move || {
                        icon_button(
                            ctx,
                            CLOSE,
                            "移除搜索记录",
                            move || self.active(Item::Delete(at.index())),
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.activate(Item::Delete(at.index()));
                            },
                        )
                    }))
            },
        )
        .test_id("search-words")
        .keyboard_taps(KeyboardTaps::Handled)
        .element_ref(&self.list)
        .flex_1()
        .content_padding_y(px(tokens::space::XS))
        .estimated_item_size(move || px(ControlScale::for_distance(ctx.get().distance).button))
        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
    }
}
