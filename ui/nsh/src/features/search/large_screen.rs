use super::words::DirectoryState;
use super::*;
use crate::kit::{
    focus::{focus_chrome, reveal_focused},
    navigation as chrome,
};
use ui_nsh_widgets::search::{self, Group};

pub(super) const HOT_LIMIT: usize = 10;

impl Search {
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
        let epoch = nsh_client::snapshots::epoch();
        status.set(DirectoryState::Loading);
        self.shell.load(
            self.words.directory[i],
            Priority::Interactive,
            move |app| nsh_client::search::hints::load(app, source, ""),
            move |result| {
                if self.shell.identity_epoch.get_untracked() != owner
                    || lifecycle() == Lifecycle::Background
                {
                    return;
                }
                match result {
                    Ok(rows) => {
                        self.shell.search_cache.with(|cache| {
                            cache.directory[i] = Some(Recent::new(owner, epoch, rows.clone()))
                        });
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

    pub(super) fn refresh_directory(self, refresh: bool) {
        let owner = self.shell.identity_epoch.get_untracked();
        for (i, tab) in [Tab::Hot, Tab::Discovery].into_iter().enumerate() {
            if !self.visible(tab) {
                continue;
            }
            if !refresh
                && let Some(rows) = self
                    .shell
                    .search_cache
                    .with(|cache| cache.directory[i].as_ref()?.get(owner).cloned())
            {
                if rows.is_empty() {
                    self.words.states[i].set(DirectoryState::Message("暂无内容".into()));
                }
                self.rows(tab).set(rows);
            } else {
                self.load_directory(tab);
            }
        }
    }

    pub(super) fn large_step(self, focus: Item, key: &str, tab: Tab, n: usize) -> Item {
        let n = if tab == Tab::Hot { n.min(HOT_LIMIT) } else { n };
        if let Item::Row(i) = focus
            && tab == Tab::Hot
            && self.two_columns()
        {
            match key {
                "left" if i % 2 == 1 => return Item::Row(i - 1),
                "right" if i % 2 == 0 && i + 1 < n => return Item::Row(i + 1),
                "up" if i < 2 => return Item::Switch(Tab::Hot),
                "up" => return Item::Row(i - 2),
                "down" if i + 2 < n => return Item::Row(i + 2),
                "down" => return focus,
                _ => {}
            }
        }
        self.tabs.with(|tabs| {
            let voice = self.can_voice_search();
            step(focus, key, Some(tab), n, tabs, voice)
        })
    }

    fn two_columns(self) -> bool {
        let p = self.shell.policy();
        if p.is_tv() {
            p.content_width() >= 840.
        } else {
            p.content_width() >= 360.
        }
    }

    pub(super) fn large_search(self, rail: PageRail) -> View {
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
                    .h(move || {
                        let p = ctx.get();
                        px(search::field_height(p.controls()).min(p.top_bar_height() - 10.))
                    })
                    .flex_row()
                    .items_center()
                    .rounded(px(tokens::radius::MD))
                    .bg(tokens::SEGMENT_TROUGH)
                    .border(move || {
                        px(if self.active(Item::Field) {
                            crate::kit::focus::focus_border_width(ctx.get())
                        } else {
                            1. / pixel_ratio().max(1.)
                        })
                    })
                    .border_color(move || {
                        if self.active(Item::Field) {
                            tokens::FOCUS_RING.rgba()
                        } else {
                            tokens::hairline()
                        }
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
                        crate::kit::search::search_input(ctx, "搜索关键词、BV 号或链接", 2048)
                            .placeholder(move || self.placeholder("搜索关键词、BV 号或链接"))
                            .px(px(6.))
                            .element_ref(&self.input)
                            .test_id("search-input")
                            .auto_focus(self.auto_focus())
                            .disabled(move || {
                                self.confirm.get() || self.pending.get() || self.listening.get()
                            })
                            .value(move || self.term.get())
                            .on_focus(move || self.focused.set(Item::Field))
                            .on_change(move |s: &str| self.edit(s))
                            .on_submit(move |s: &str| self.submit(s)),
                    )
                    .children(self.can_voice_search().then(|| {
                        chrome::toolbar_button(
                            ctx,
                            MICROPHONE,
                            "语音搜索",
                            move || self.active(Item::Voice),
                            move || self.listening.get(),
                            move || {
                                self.shell.note_touch_input();
                                self.activate(Item::Voice);
                            },
                        )
                        .test_id("search-voice")
                    })),
            ),
            chrome::actions(),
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
                                move || {
                                    self.listening.get()
                                        || self.pending.get()
                                        || !self.error.get().is_empty()
                                },
                                move || {
                                    label(
                                        move || {
                                            if self.listening.get() {
                                                "正在聆听…".into()
                                            } else if self.pending.get() {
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
                            .child(self.group(Tab::History))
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
        crate::kit::transition::page(ctx)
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

    pub(super) fn group(self, tab: Tab) -> View {
        let ctx = self.shell.ui_ctx;
        let rows = self.rows(tab);
        let title = match tab {
            Tab::History if !self.shell.tv => "最近搜索",
            Tab::History => "搜索历史",
            Tab::Discovery => "搜索发现",
            Tab::Hot => "热搜",
            Tab::Suggestions => "在线联想",
        };
        view()
            .w_full()
            .when(self.shell.tv, |v| {
                v.rounded(px(6.))
                    .border_1()
                    .border_color(tokens::BORDER)
                    .bg(tokens::SURFACE)
                    .p(px(10.))
            })
            .when(!self.shell.tv, |v| {
                v.pb(px(10.))
                    .border_b(px(1. / pixel_ratio().max(1.)))
                    .border_color(tokens::BORDER)
            })
            .gap(px(5.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .child(if !self.shell.tv && tab != Tab::Suggestions {
                        let glyph = match tab {
                            Tab::History => HISTORY,
                            Tab::Hot => FLAME,
                            _ => SEARCH,
                        };
                        view()
                            .test_id(tab.id())
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .h(px(32.))
                            .child(icon(glyph, 16., || tokens::MUTED.rgba()))
                            .child(label(title, 14., tokens::INK).font_weight(FontWeight::SEMIBOLD))
                            .into_element()
                    } else if tab == Tab::Suggestions {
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
                    .child(
                        (!self.shell.tv
                            && (tab == Tab::Hot
                                || (tab == Tab::Discovery && !self.visible(Tab::Hot))))
                        .then(|| {
                            crate::kit::controls::sized_icon_button(
                                ctx,
                                REFRESH,
                                "刷新搜索推荐",
                                32.,
                                move || self.active(Item::Refresh),
                                || false,
                                move || {
                                    self.shell.note_touch_input();
                                    self.activate(Item::Refresh);
                                },
                            )
                            .test_id("search-refresh")
                        }),
                    )
                    .child(
                        (!self.shell.tv
                            && (tab == Tab::Discovery
                                || (tab == Tab::Hot && !self.visible(Tab::Discovery))))
                        .then(|| self.topics_link()),
                    )
                    .child((tab == Tab::History).then(|| {
                        view()
                            .flex_row()
                            .items_center()
                            .children(
                                (self.shell.tv && self.visible(Tab::Suggestions))
                                    .then(|| self.switch(Tab::Suggestions, "联想")),
                            )
                            .child(when(
                                move || {
                                    !self.shell.tv && rows.with(Vec::len) > super::panel::RECENT
                                },
                                move || {
                                    crate::kit::controls::pill_button(
                                        ctx,
                                        None,
                                        move || {
                                            if self.expanded.get() {
                                                "收起"
                                            } else {
                                                "展开"
                                            }
                                        },
                                        move || self.active(Item::Expand),
                                        || false,
                                        move || self.activate(Item::Expand),
                                    )
                                    .test_id("search-expand")
                                },
                            ))
                            .child(when(
                                move || !rows.with(Vec::is_empty),
                                move || {
                                    chrome::toolbar_button(
                                        ctx,
                                        ERASE,
                                        "清空搜索记录",
                                        move || self.active(Item::Clear),
                                        || false,
                                        move || self.activate(Item::Clear),
                                    )
                                    .test_id("clear-searches")
                                },
                            ))
                    })),
            )
            .child(dynamic(move || {
                let mut words = rows.get();
                if tab == Tab::Hot {
                    words.truncate(HOT_LIMIT);
                }
                if tab == Tab::History && !self.shell.tv && !self.expanded.get() {
                    words.truncate(super::panel::RECENT);
                }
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
                let group = tab.group();
                Some(search::words(group, &words, self.two_columns(), |i, s| {
                    self.term_button(tab, group, i, s)
                }))
            }))
    }

    fn term_button(self, tab: Tab, group: Group, i: usize, term: String) -> View {
        let ctx = self.shell.ui_ctx;
        let active = move || self.words.tab.get() == tab;
        let focused = move || active() && self.active(Item::Row(i));
        let mut word = search::word(ctx, group, i, term.clone(), focused, move || {
            self.shell.note_touch_input();
            self.submit(&term);
        });
        word.button = word.button.bind_test_id(move || {
            if active() {
                format!("search-word-{i}")
            } else {
                format!("{}-word-{i}", tab.id())
            }
        });
        word.into_view(
            ctx,
            move || {
                let p = ctx.get();
                let rail = if p.is_tv() { p.rail_width() } else { 0. };
                (p.content_width() - rail - 64.).clamp(102., 290.)
            },
            (tab == Tab::History).then(|| {
                crate::kit::controls::sized_icon_button(
                    ctx,
                    CLOSE,
                    "移除搜索记录",
                    if ctx.get_untracked().is_tv() {
                        34.
                    } else {
                        32.
                    },
                    move || active() && self.active(Item::Delete(i)),
                    || false,
                    move || {
                        self.words.tab.set(Tab::History);
                        self.remove(Some(i))
                    },
                )
                .test_id(&format!("search-remove-{i}"))
            }),
        )
    }
}
