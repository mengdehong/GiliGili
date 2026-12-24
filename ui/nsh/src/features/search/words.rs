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

#[derive(Clone, Copy)]
pub(super) struct Words {
    pub(super) tab: Signal<Tab>,
    suggestions: Signal<Vec<String>>,
    hot: Signal<Vec<String>>,
    discovery: Signal<Vec<String>>,
    prompt: Signal<String>,
    loading: Signal<bool>,
    pub(super) request: Task,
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
        if !self.is_global() || self.pending.get_untracked() || self.confirm.get_untracked() {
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
        if self.rows(tab).with_untracked(|r| !r.is_empty()) {
            self.list.scroll_to_index(0, Percentage(0.), px(0.), false);
        }
    }

    fn request_words(self, tab: Tab) {
        let words = self.words;
        words.request.cancel();
        words.loading.set(false);
        words.prompt.set(String::new());
        let Some(source) = tab.source() else { return };
        let rows = self.rows(tab);
        let mut term = String::new();
        if tab == Tab::Suggestions {
            rows.set(vec![]);
            term = self.term.get_untracked();
            if !hints::suggestible(&term) {
                words.prompt.set("仅在此页将输入的关键词发送给哔哩哔哩。请输入 2 至 64 个字，链接和编号不参与联想。".into());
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
        self.words.request.cancel();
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
                        if matches!(self.scope, Scope::Within(Area::Topics, _)) {
                            "输入话题关键词，留空浏览话题广场。本机不保留话题搜索记录。".into()
                        } else {
                            "留空查看全部条目。列表内搜索不写入搜索记录。".into()
                        }
                    } else if self.words.tab.get() == Tab::History {
                        if self.shell.preferences.with(|p| p.remember()) {
                            "暂无搜索记录。支持 BV、av、cv、图文、直播和 UP 主空间链接。".into()
                        } else {
                            "当前不记录本机搜索。提交关键词或选择联想仍会发送网络请求。".into()
                        }
                    } else if self.words.loading.get() {
                        "正在加载…".into()
                    } else {
                        self.words.prompt.get()
                    }
                })
                .number_of_lines(3)
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).meta))
                .text_color(rgb(tokens::MUTED)),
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
            .children(Tab::ALL.into_iter().map(move |tab| {
                let focus = move || self.active(Item::Switch(tab));
                let selected = move || current.get() == tab;
                view()
                    .flex_1()
                    .relative()
                    .h_full()
                    .max_w(px(120.))
                    .items_center()
                    .justify_center()
                    .rounded(px(tokens::radius::SM))
                    .border(move || px(crate::kit::focus::focus_border_width(ctx.get())))
                    .border_color(move || {
                        if shows_focus(ctx.get(), focus()) {
                            rgb(tokens::FOCUS_RING)
                        } else {
                            tokens::transparent()
                        }
                    })
                    .bg(move || {
                        if shows_focus(ctx.get(), focus()) {
                            rgb(tokens::FOCUS_SURFACE)
                        } else {
                            tokens::transparent()
                        }
                    })
                    .hover(|s| s.bg(rgb(tokens::HOVER).opacity(0.65)))
                    .active(|s| s.opacity(0.75))
                    .role(AccessibilityRole::Tab)
                    .test_id(tab.id())
                    .label(if tab == Tab::Suggestions {
                        "在线搜索联想"
                    } else {
                        tab.title()
                    })
                    .accessibility_state(move || {
                        selection(selected() || shows_focus(ctx.get(), focus()))
                    })
                    .on_press(move || {
                        self.shell.note_touch_input();
                        self.change_tab(tab, true);
                    })
                    .child(dynamic(move || {
                        let weight = if selected() {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        };
                        text(tab.title())
                            .text_size(
                                move || px(TypeScale::for_distance(ctx.get().distance).label),
                            )
                            .text_color(move || {
                                let is_focused = shows_focus(ctx.get(), focus());
                                rgb(if selected() || is_focused {
                                    tokens::INK
                                } else {
                                    tokens::MUTED
                                })
                            })
                            .font_weight(weight)
                            .number_of_lines(1)
                    }))
                    .child(when(selected, move || {
                        view()
                            .absolute()
                            .left(px(tokens::space::MD))
                            .right(px(tokens::space::MD))
                            .bottom(px(2.))
                            .h(px(2.))
                            .rounded(px(1.))
                            .bg(rgb(tokens::ACCENT))
                            .pointer_events(PointerEvents::None)
                    }))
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
                                            rgb(if at.index() < 3 {
                                                tokens::ACCENT
                                            } else {
                                                tokens::MUTED
                                            })
                                        })
                                        .number_of_lines(1)
                                },
                            )
                            .otherwise(move || {
                                when(recent, || icon(HISTORY, 19., || rgb(tokens::MUTED)))
                                    .otherwise(|| icon(SEARCH, 19., || rgb(tokens::MUTED)))
                            }),
                        )
                        .child(
                            text(term)
                                .flex_1()
                                .min_w_0()
                                .text_size(move || {
                                    px(TypeScale::for_distance(ctx.get().distance).body)
                                })
                                .text_color(rgb(tokens::INK))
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
