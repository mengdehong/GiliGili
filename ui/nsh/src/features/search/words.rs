use std::time::Duration;

use nsh_client::search::hints;

use super::*;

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
        if self.is_global() {
            if !self.shell.tv {
                self.focused.set(Item::Field);
                if self.visible(Tab::Suggestions) && hints::suggestible(value) {
                    self.request_words(Tab::Suggestions);
                } else {
                    self.words.tab.set(Tab::History);
                    self.words.request.cancel();
                    self.words.loading.set(false);
                    self.words.prompt.set(String::new());
                    self.words.suggestions.set(vec![]);
                }
            } else if self.words.tab.get_untracked() == Tab::Suggestions {
                self.focused.set(Item::Field);
                self.request_words(Tab::Suggestions);
            }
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
        if !self.shell.tv && tab == Tab::Suggestions && already {
            self.words.tab.set(Tab::History);
            self.request_words(Tab::History);
            self.focus(Item::Field);
            return;
        }
        self.words.tab.set(tab);
        self.error.set(String::new());
        if explicit
            && tab == Tab::Suggestions
            && (!self.shell.tv || self.term.with_untracked(|s| s.trim().is_empty()))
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
    }

    pub(super) fn request_words(self, tab: Tab) {
        let words = self.words;
        words.request.cancel();
        words.loading.set(false);
        words.prompt.set(String::new());
        if matches!(tab, Tab::Hot | Tab::Discovery) {
            if self.rows(tab).with_untracked(Vec::is_empty) && !self.loading_directory(tab) {
                self.load_directory(tab);
            }
            return;
        }
        if tab != Tab::Suggestions {
            return;
        }
        words.tab.set(Tab::Suggestions);
        let rows = words.suggestions;
        rows.set(vec![]);
        let term = self.term.get_untracked();
        if !hints::suggestible(&term) {
            words
                .prompt
                .set("输入 2 至 64 个字获取联想。关键词会发给哔哩哔哩，链接和编号除外。".into());
            return;
        }
        let shell = self.shell;
        let client = shell.client.get();
        let epoch = shell.identity_epoch.get_untracked();
        words.loading.set(true);
        let requested = term.clone();
        words.request.start(async move {
            timer(Duration::from_millis(250)).await;
            let valid = move || {
                shell.identity_epoch.get_untracked() == epoch
                    && (!shell.tv || words.tab.get_untracked() == tab)
                    && self.term.with_untracked(|current| current == &requested)
                    && lifecycle() != Lifecycle::Background
            };
            if !valid() {
                words.loading.set(false);
                return;
            }
            let result = client
                .read(Priority::Interactive, move |app| {
                    hints::load(app, hints::Source::Suggestions, &term)
                })
                .await;
            words.loading.set(false);
            if !valid() {
                return;
            }
            match result {
                Ok(mut items) if !shell.tv => {
                    self.term.with_untracked(|term| {
                        items.retain(|item| !item.eq_ignore_ascii_case(term.trim()));
                    });
                    rows.set(items);
                }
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
            if self.shell.tv {
                self.words.prompt.set("选择上方栏目重新加载。".into());
            }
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
                    if matches!(self.scope, Scope::Within(Area::Live, _)) {
                        "打开直播间"
                    } else if matches!(self.scope, Scope::Within(Area::Topics, _)) {
                        "留空返回话题广场。本机不保存搜索记录。"
                    } else {
                        "留空查看全部。列表内搜索不保存记录。"
                    }
                })
                .number_of_lines(3)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(tokens::MUTED),
            )
    }
}
