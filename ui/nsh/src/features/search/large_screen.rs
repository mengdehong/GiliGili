use super::words::DirectoryState;
use super::*;
use crate::kit::{
    focus::{focus_chrome, reveal_focused},
    navigation as chrome,
};

impl Search {
    pub(super) fn is_large(self) -> bool {
        self.shell.family == UiFamily::LargeScreen && self.is_global()
    }

    pub(super) fn loading_directory(self, tab: Tab) -> bool {
        self.words.states[usize::from(tab == Tab::Discovery)].get_untracked()
            == DirectoryState::Loading
    }

    pub(super) fn load_directory(self, tab: Tab) {
        if !self.visible(tab) {
            return;
        }
        let Some(source) = tab.source() else { return };
        let i = usize::from(tab == Tab::Discovery);
        let status = self.words.states[i];
        let owner = self.shell.identity_epoch.get_untracked();
        status.set(DirectoryState::Loading);
        self.shell.load(
            self.words.directory[i],
            Priority::Interactive,
            move |app| mobile_client::search::hints::load(app, source, ""),
            move |result| {
                if self.shell.identity_epoch.get_untracked() != owner
                    || lifecycle() == Lifecycle::Background
                {
                    return;
                }
                match result {
                    Ok(rows) => {
                        status.set(if rows.is_empty() {
                            DirectoryState::Message("暂无内容".into())
                        } else {
                            DirectoryState::Idle
                        });
                        self.rows(tab).set(rows);
                    }
                    Err(e) => status.set(DirectoryState::Message(describe(&e))),
                }
            },
        );
    }

    pub(super) fn refresh_directory(self) {
        for tab in [Tab::Hot, Tab::Discovery] {
            self.load_directory(tab);
        }
    }

    pub(super) fn large_step(self, focus: Item, key: &str, tab: Tab, n: usize) -> Item {
        if let Item::Row(i) = focus
            && tab == Tab::Hot
            && self.two_columns()
        {
            let half = n.div_ceil(2);
            match key {
                "left" if i >= half => return Item::Row(i - half),
                "right" if i + half < n => return Item::Row(i + half),
                "up" if i == half => return Item::Switch(Tab::Hot),
                "down" if i + 1 == half => return focus,
                _ => {}
            }
        }
        self.tabs.with(|tabs| {
            if self.shell.policy().is_tablet() && self.history.with_untracked(Vec::is_empty) {
                let visible = tabs.strip_prefix(&[Tab::History]).unwrap_or(tabs);
                let current = if tab == Tab::History {
                    visible.first().copied()
                } else {
                    Some(tab)
                };
                return step(focus, key, current, n, visible);
            }
            step(focus, key, Some(tab), n, tabs)
        })
    }

    fn two_columns(self) -> bool {
        let p = self.shell.policy();
        p.content_width() >= 840.
    }

    pub(super) fn large_search(self, rail: PageRail) -> View {
        self.refresh_directory();
        let ctx = self.shell.ui_ctx;
        let bar = chrome::toolbar_at(
            ctx,
            || false,
            chrome::actions()
                .child(
                    chrome::history_button(
                        ctx,
                        false,
                        || true,
                        move || self.active(Item::Back),
                        move || self.back(),
                    )
                    .test_id("search-back"),
                )
                .child(chrome::history_button(ctx, true, || false, || false, || {})),
            view().w_full().items_center().child(
                view()
                    .w_full()
                    .max_w(px(560.))
                    .flex_row()
                    .items_center()
                    .rounded(px(4.))
                    .bg(tokens::BORDER)
                    .border_1()
                    .border_color(move || {
                        (if self.focused.get() == Item::Field {
                            tokens::ACCENT
                        } else {
                            tokens::INPUT
                        })
                        .rgba()
                    })
                    .child(dynamic(move || {
                        let (glyph, name) = if self.term.with(|t| t.trim().is_empty())
                            && self.default_word.get().is_none()
                            && (self.visible(Tab::Hot) || self.visible(Tab::Discovery))
                        {
                            (REFRESH, "刷新搜索推荐")
                        } else {
                            (SEARCH, "开始搜索")
                        };
                        chrome::toolbar_button(
                            ctx,
                            glyph,
                            name,
                            move || self.active(Item::Submit),
                            || false,
                            move || self.activate(Item::Submit),
                        )
                        .test_id("search-submit")
                    }))
                    .child(
                        search_field(ctx, "搜索关键词、BV 号或链接", 2048, move || {
                            self.active(Item::Field)
                        })
                        .placeholder(move || self.placeholder("搜索关键词、BV 号或链接"))
                        .border(px(0.))
                        .bg(tokens::BORDER)
                        .h(move || px(ctx.get().top_bar_height() - 14.))
                        .element_ref(&self.input)
                        .test_id("search-input")
                        .auto_focus(self.auto_focus())
                        .disabled(move || self.confirm.get() || self.pending.get())
                        .value(move || self.term.get())
                        .on_focus(move || self.focused.set(Item::Field))
                        .on_change(move |s: &str| self.edit(s))
                        .on_submit(move |s: &str| self.submit(s)),
                    ),
            ),
            chrome::actions().child(ctx.get_untracked().is_tablet().then(|| {
                chrome::actions()
                    .child(when(
                        move || self.visible(Tab::Hot) || self.visible(Tab::Discovery),
                        move || {
                            chrome::toolbar_button(
                                ctx,
                                REFRESH,
                                "刷新",
                                || false,
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.refresh_directory();
                                },
                            )
                            .test_id("search-refresh")
                        },
                    ))
                    .child(dynamic(move || {
                        let mode = self.shell.preferences.with(|p| p.history_mode);
                        let hidden = mode != mobile_client::preferences::HistoryMode::Remember;
                        chrome::toolbar_button(
                            ctx,
                            if hidden { HIDDEN } else { EYE },
                            "本机观看和搜索记录",
                            || false,
                            move || hidden,
                            move || {
                                self.shell.note_touch_input();
                                dismiss_keyboard();
                                self.recording_open.set(true);
                            },
                        )
                        .test_id("search-recording")
                    }))
            })),
        );
        let contents = scroll()
            .flex_1()
            .keyboard_taps(KeyboardTaps::Handled)
            .on_scroll_drag_start(move |_: &Point<Points>| self.shell.note_touch_input())
            .child(
                view()
                    .w_full()
                    .items_center()
                    .px(px(12.))
                    .pt(px(8.))
                    .pb(px(32.))
                    .child(
                        view()
                            .w_full()
                            .max_w(px(1120.))
                            .gap(px(12.))
                            .child(when(
                                move || self.pending.get() || !self.error.get().is_empty(),
                                move || {
                                    label(
                                        move || {
                                            if self.pending.get() {
                                                "正在处理…".into()
                                            } else {
                                                self.error.get()
                                            }
                                        },
                                        14.,
                                        tokens::MUTED,
                                    )
                                },
                            ))
                            .child(when(
                                move || self.words.tab.get() == Tab::Suggestions,
                                move || self.group(Tab::Suggestions),
                            ))
                            .child(dynamic(move || {
                                if self.shell.policy().is_tablet()
                                    && self.rows(Tab::History).with(Vec::is_empty)
                                {
                                    return self.visible(Tab::Suggestions).then(|| {
                                        view()
                                            .flex_row()
                                            .justify_end()
                                            .child(self.switch(Tab::Suggestions, "联想"))
                                    });
                                }
                                Some(self.group(Tab::History))
                            }))
                            .child(dynamic(move || {
                                match (self.visible(Tab::Hot), self.visible(Tab::Discovery)) {
                                    (false, false) => return view(),
                                    (true, false) => return self.group(Tab::Hot),
                                    (false, true) => return self.group(Tab::Discovery),
                                    _ => {}
                                }
                                let wide = ctx.get().content_width() >= 680.;
                                let first = self.group(Tab::Hot);
                                let side = view().gap(px(12.)).child(self.group(Tab::Discovery));
                                if wide {
                                    view()
                                        .flex_row()
                                        .items_start()
                                        .gap(px(12.))
                                        .child(
                                            view()
                                                .flex_grow(2.)
                                                .basis(px(0.))
                                                .min_w_0()
                                                .child(first),
                                        )
                                        .child(side.flex_1().min_w_0())
                                } else {
                                    view().gap(px(12.)).child(side).child(first)
                                }
                            })),
                    ),
            );
        view()
            .absolute()
            .inset_0()
            .bg(tokens::BG)
            .child(bar)
            .child(
                rail.body(
                    ctx,
                    view()
                        .flex_1()
                        .min_h_0()
                        .pr(move || px(ctx.get().overscan_padding().right))
                        .pb(move || {
                            px(ctx.get().overscan_padding().bottom.max(keyboard_height().0))
                        })
                        .child(contents),
                    || false,
                ),
            )
            .child(when(self.recording_open, move || {
                settings::recording(self.shell, move || {
                    self.recording_open.set(false);
                    if self.shell.preferences.with_untracked(|p| p.remember()) {
                        self.read_history();
                    } else {
                        self.read.cancel();
                        self.history.set(vec![]);
                    }
                })
            }))
    }

    fn switch(self, tab: Tab, title: &'static str) -> View {
        let ctx = self.shell.ui_ctx;
        let focused = move || self.active(Item::Switch(tab));
        let selected = move || self.words.tab.get() == tab;
        let btn = view()
            .test_id(tab.id())
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(title)
            .accessibility_state(move || selection(selected() || focused()))
            .px(px(3.))
            .h(px(32.))
            .justify_center()
            .on_press(move || {
                self.shell.note_touch_input();
                self.change_tab(tab, true);
            })
            .child(
                text(title)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label))
                    .text_color(move || {
                        (if tab == Tab::Suggestions || focused() {
                            tokens::ACCENT
                        } else {
                            tokens::INK
                        })
                        .rgba()
                    }),
            );
        focus_chrome(btn, ctx, focused, || false, tokens::radius::SM)
    }

    fn group(self, tab: Tab) -> View {
        let ctx = self.shell.ui_ctx;
        let rows = self.rows(tab);
        let title = match tab {
            Tab::History => "搜索历史",
            Tab::Discovery => "搜索发现",
            Tab::Hot => "热搜",
            Tab::Suggestions => "在线联想",
        };
        view()
            .w_full()
            .rounded(px(6.))
            .border_1()
            .border_color(tokens::BORDER)
            .bg(tokens::SURFACE)
            .p(px(10.))
            .gap(px(5.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .child(if tab == Tab::Suggestions {
                        label(title, 14., tokens::INK).into_element()
                    } else {
                        self.switch(tab, title).into_element()
                    })
                    .child(when(
                        move || tab == Tab::History && rows.with(Vec::is_empty),
                        move || {
                            label(
                                move || {
                                    if self.shell.preferences.with(|p| p.remember()) {
                                        "暂无搜索记录".to_owned()
                                    } else {
                                        "本机不保存记录".to_owned()
                                    }
                                },
                                13.,
                                tokens::MUTED,
                            )
                        },
                    ))
                    .child(view().flex_1())
                    .child((tab == Tab::History).then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .children(
                                self.visible(Tab::Suggestions)
                                    .then(|| self.switch(Tab::Suggestions, "联想")),
                            )
                            .child(when(
                                move || !rows.with(Vec::is_empty),
                                move || {
                                    chrome::toolbar_button(
                                        ctx,
                                        ERASE,
                                        "清空搜索记录",
                                        move || self.active(Item::Clear),
                                        || false,
                                        move || {
                                            self.words.tab.set(Tab::History);
                                            self.activate(Item::Clear)
                                        },
                                    )
                                    .test_id("clear-searches")
                                },
                            ))
                    })),
            )
            .child(dynamic(move || {
                let words = rows.get();
                if tab == Tab::History && words.is_empty() {
                    return None;
                }
                if words.is_empty() {
                    return Some(
                        view().p(px(6.)).child(
                            text(move || match tab {
                                Tab::History => unreachable!(),
                                Tab::Suggestions => {
                                    if self.words.loading.get() {
                                        "正在加载…".into()
                                    } else {
                                        self.words.prompt.get()
                                    }
                                }
                                _ => {
                                    match self.words.states[usize::from(tab == Tab::Discovery)]
                                        .get()
                                    {
                                        DirectoryState::Loading => "正在加载…".into(),
                                        DirectoryState::Message(s) => s,
                                        DirectoryState::Idle => String::new(),
                                    }
                                }
                            })
                            .text_color(tokens::MUTED)
                            .number_of_lines(3)
                            .text_size(move || {
                                px(TypeScale::for_distance(ctx.get().distance).meta)
                            }),
                        ),
                    );
                }
                if tab == Tab::Hot && self.two_columns() {
                    let half = words.len().div_ceil(2);
                    return Some(view().flex_row().gap(px(10.)).children(
                        words.chunks(half).enumerate().map(|(column, chunk)| {
                            view().flex_1().min_w_0().children(
                                chunk.iter().enumerate().map(|(i, s)| {
                                    self.term_button(tab, column * half + i, s.clone())
                                }),
                            )
                        }),
                    ));
                }
                Some(
                    view()
                        .when(matches!(tab, Tab::History | Tab::Discovery), |v| {
                            v.flex_row().flex_wrap().gap(px(5.))
                        })
                        .children(
                            words
                                .into_iter()
                                .enumerate()
                                .map(|(i, s)| self.term_button(tab, i, s)),
                        ),
                )
            }))
    }

    fn term_button(self, tab: Tab, i: usize, term: String) -> View {
        let ctx = self.shell.ui_ctx;
        let active = move || self.words.tab.get() == tab;
        let focused = move || active() && self.active(Item::Row(i));
        let chip = matches!(tab, Tab::Discovery | Tab::History);
        let body = view()
            .min_w_0()
            .flex_row()
            .items_center()
            .when(!chip, |v| v.flex_1())
            .element_ref(&reveal_focused(ctx, focused))
            .role(AccessibilityRole::Button)
            .label(term.clone())
            .accessibility_state(move || selection(focused()))
            .on_press(move || {
                self.shell.note_touch_input();
                self.submit(&term)
            })
            .child((tab == Tab::Hot).then(|| {
                text((i + 1).to_string())
                    .w(px(30.))
                    .text_size(px(13.))
                    .text_color(if i < 3 { tokens::ACCENT } else { tokens::MUTED })
            }))
            .child(
                text(move || {
                    self.rows(tab)
                        .with(|r| r.get(i).cloned().unwrap_or_default())
                })
                .flex_shrink(1.)
                .min_w_0()
                .number_of_lines(1)
                .text_color(if chip { tokens::MUTED } else { tokens::INK })
                .text_size(move || px(TypeScale::for_distance(ctx.get().distance).label)),
            );
        let button = focus_chrome(body, ctx, focused, || false, if chip { 99. } else { 4. })
            .bind_test_id(move || {
                if active() {
                    format!("search-word-{i}")
                } else {
                    format!("{}-word-{i}", tab.id())
                }
            });
        view()
            .flex_row()
            .min_w_0()
            .items_center()
            .h(move || px(if ctx.get().is_tv() { 38. } else { 32. }))
            .when(chip, |v| {
                v.bg(tokens::HOVER).rounded(px(99.)).max_w(move || {
                    px(
                        (ctx.get().content_width() - ctx.get().rail_width() - 64.)
                            .clamp(102., 290.),
                    )
                })
            })
            .child(if chip {
                button.h_full().px(px(8.)).flex_shrink(1.)
            } else {
                button.h_full()
            })
            .child((tab == Tab::History).then(|| {
                crate::kit::controls::sized_icon_button(
                    ctx,
                    CLOSE,
                    "移除搜索记录",
                    if ctx.get_untracked().is_tv() {
                        34.
                    } else {
                        28.
                    },
                    move || active() && self.active(Item::Delete(i)),
                    || false,
                    move || {
                        self.words.tab.set(Tab::History);
                        self.remove(Some(i))
                    },
                )
            }))
    }
}
