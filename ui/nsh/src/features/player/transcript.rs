//! Virtual transcript in the detail pane. The playback clock changes only
//! the highlighted row and the follow scroll. Text search never uses the
//! online search service or appends to the keyword history.
use mobile_client::captions::Transcript;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Focus {
    Close,
    Search,
    Follow,
    Row(usize),
}

#[derive(Clone, Copy)]
pub(super) struct Reader {
    pub(super) open: Signal<bool>,
    pub(super) restore_full: Stored<bool>,
    focus: Signal<Focus>,
    input: ElementRef,
    list: ElementRef,
    query: Signal<String>,
    following: Signal<bool>,
    results: Signal<Option<Arc<[usize]>>>,
    pending: Signal<bool>,
    pub(super) load: Task,
    document: Signal<Option<Arc<Transcript>>>,
    search: Task,
    scroll: Task,
}

impl Reader {
    pub(super) fn new() -> Self {
        Self {
            open: signal(false),
            restore_full: stored(false),
            focus: signal(Focus::Close),
            input: element_ref(),
            list: element_ref(),
            query: signal(String::new()),
            following: signal(true),
            results: signal(None),
            pending: signal(false),
            load: Task::new(),
            document: signal_with(None, SignalEquals::Never),
            search: Task::new(),
            scroll: Task::new(),
        }
    }

    fn reset(self) {
        self.search.cancel();
        self.scroll.cancel();
        self.query.set(String::new());
        self.results.set(None);
        self.pending.set(false);
        self.following.set(true);
    }

    fn resolve(self, row: usize) -> Option<usize> {
        self.results.with(|rows| match rows {
            Some(rows) => rows.get(row).copied(),
            None => Some(row),
        })
    }

    fn focus(self, focus: Focus) {
        self.focus.set(focus);
        if focus == Focus::Search {
            self.following.set(false);
            self.input.focus();
        } else {
            self.input.blur();
            dismiss_keyboard();
        }
        if let Focus::Row(row) = focus {
            self.reveal(row);
        }
    }

    fn reveal(self, row: usize) {
        self.scroll.start(async move {
            next_frame().await;
            if self.open.get_untracked() {
                self.list
                    .scroll_to_index(row as u32, Percentage(0.37), px(0.), false);
            }
        });
    }
}

impl Player {
    fn transcript(self) -> Option<Arc<Transcript>> {
        self.reader.document.get().or_else(|| {
            self.captions
                .content
                .with(|s| s.as_ref().map(|s| s.primary.clone()))
        })
    }

    pub(super) fn find_caption(self) {
        if let Some(doc) = self.transcript() {
            self.open_reader(doc);
            let reader = self.reader;
            spawn(async move {
                next_frame().await;
                if reader.open.get_untracked() {
                    reader.focus(Focus::Search);
                }
            });
        } else {
            self.subtitle_menu();
        }
    }

    pub(super) fn open_reader(self, doc: Arc<Transcript>) {
        if self.shell.in_pip.get_untracked() || self.downloading.get_untracked() {
            return;
        }
        let reader = self.reader;
        reader.document.set(Some(doc.clone()));
        if !reader.open.get_untracked() {
            self.drawer.set(None);
            let exit = self.full.get_untracked() && !self.shell.policy_untracked().is_tablet();
            reader.restore_full.replace(exit);
            if exit {
                self.set_full(false);
            }
        }
        reader.reset();
        self.tool.set(None);
        reader.open.set(true);
        reader.focus(Focus::Row(
            doc.nearest(self.position(), self.captions.delay.get_untracked()),
        ));
    }

    pub(in crate::features) fn close_reader(self) {
        self.reader.load.cancel();
        self.reader.document.set(None);
        if !self.reader.open.get_untracked() {
            return;
        }
        self.reader.open.set(false);
        self.reader.input.blur();
        self.reader.reset();
        dismiss_keyboard();
        if self.reader.restore_full.replace(false) {
            self.set_full(true);
        }
    }

    pub(in crate::features) fn reading(self) -> bool {
        self.reader.open.get()
    }

    fn count_lines(self) -> usize {
        self.reader.results.with(|v| {
            v.as_ref().map_or_else(
                || self.transcript().map_or(0, |doc| doc.lines().len()),
                |rows| rows.len(),
            )
        })
    }

    fn filter_text(self, term: &str, submit: bool) {
        let Some(doc) = self.transcript() else { return };
        let reader = self.reader;
        let term: String = term.chars().take(96).collect();
        reader.query.set(term.clone());
        reader.following.set(false);
        reader.search.cancel();
        if submit {
            reader.input.blur();
            dismiss_keyboard();
        }
        if term.trim().is_empty() {
            reader.reset();
            reader.following.set(submit);
            let i = doc.nearest(self.position(), self.captions.delay.get_untracked());
            if submit {
                reader.focus(Focus::Row(i));
            } else {
                reader.reveal(i);
            }
            return;
        }
        reader.pending.set(true);
        let client = self.shell.client.get();
        reader.search.start(async move {
            if !submit {
                timer(Duration::from_millis(125)).await;
            }
            let result = client
                .read(Priority::Interactive, move |_| Ok(doc.search(&term)))
                .await;
            reader.pending.set(false);
            let Ok(rows) = result else {
                reader.results.set(Some(Arc::from([])));
                self.message("暂时无法筛选字幕");
                return;
            };
            let empty = rows.is_empty();
            reader.results.set(Some(rows.into()));
            if submit {
                reader.focus(if empty { Focus::Follow } else { Focus::Row(0) });
            } else if !empty {
                reader.reveal(0);
            }
        });
    }

    fn follow_playback(self) {
        let Some(doc) = self.transcript() else { return };
        self.reader.reset();
        self.reader.focus(Focus::Row(
            doc.nearest(self.position(), self.captions.delay.get_untracked()),
        ));
    }

    fn jump_to_line(self, row: usize) {
        let reader = self.reader;
        if reader.pending.get_untracked() {
            return;
        }
        let Some(doc) = self.transcript() else { return };
        let Some(index) = reader.resolve(row) else {
            return;
        };
        let Some(ms) = doc.start(index, self.captions.delay.get_untracked()) else {
            return;
        };
        let duration = self.status.with_untracked(|s| s.duration_ms);
        if duration != 0 && ms >= duration {
            self.message("此条字幕超出可播放范围");
            return;
        }
        reader
            .following
            .set(reader.results.with_untracked(Option::is_none));
        reader.focus(Focus::Row(row));
        self.command("seek", json!(ms));
    }

    pub(super) fn reader_key(self, key: &str) -> bool {
        let reader = self.reader;
        if !reader.open.get_untracked() {
            return false;
        }
        let at = reader.focus.get_untracked();
        let count = untracked(|| self.count_lines());
        let current = self.transcript().map_or(0, |doc| {
            if reader.results.with_untracked(Option::is_some) {
                0
            } else {
                doc.nearest(self.position(), self.captions.delay.get_untracked())
            }
        });
        let next = match (at, step_key(key, false)) {
            (
                _,
                "toggle" | "pause" | "play" | "forward" | "rewind" | "previous" | "next" | "menu",
            ) => return false,
            (_, "search") => Focus::Search,
            (Focus::Close, "ok" | "left") | (Focus::Row(_), "left") => {
                self.close_reader();
                return true;
            }
            (Focus::Close, "right") | (Focus::Follow, "left") => Focus::Search,
            (Focus::Search, "right") => Focus::Follow,
            (Focus::Search, "left") => Focus::Close,
            (Focus::Search, "ok") => Focus::Search,
            (Focus::Row(_), "right") | (Focus::Follow, "ok") => {
                self.follow_playback();
                return true;
            }
            (Focus::Row(i), "ok") => {
                self.jump_to_line(i);
                return true;
            }
            (Focus::Row(0), "up") => Focus::Close,
            (Focus::Row(i), "up") => Focus::Row(i - 1),
            (Focus::Row(i), "down") => Focus::Row((i + 1).min(count.saturating_sub(1))),
            (Focus::Row(i), "pageDown") => Focus::Row((i + 6).min(count.saturating_sub(1))),
            (Focus::Row(i), "pageUp") => Focus::Row(i.saturating_sub(6)),
            (_, "down" | "pageDown") if count > 0 => Focus::Row(current),
            (_, "up") => Focus::Close,
            _ => return true,
        };
        reader.following.set(false);
        reader.focus(next);
        true
    }

    pub(in crate::features) fn reader_view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let tv = ctx.get_untracked().is_tv();
        let reader = self.reader;
        let size = if tv { 48. } else { 42. };
        let focused =
            move |target| kit::focus::shows_focus(ctx.get(), reader.focus.get() == target);
        let active = computed(move || {
            let doc = self.transcript()?;
            doc.active(
                self.status.with(|s| s.position_ms),
                self.captions.delay.get(),
            )
        });
        effect(move || {
            if reader.following.get()
                && let Some(index) = active.get()
            {
                reader.focus.set(Focus::Row(index));
                reader.reveal(index);
            }
        });
        view()
            .absolute()
            .inset_0()
            .bg(BG)
            .test_id("transcript")
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .p(px(7.))
                    .flex_none()
                    .child(crate::kit::controls::sized_icon_button(
                        self.shell.ui_ctx,
                        BACK,
                        "关闭字幕文本",
                        size,
                        move || focused(Focus::Close),
                        || false,
                        move || self.close_reader(),
                    ))
                    .child(
                        nsh_core::element::input()
                            .element_ref(&reader.input)
                            .test_id("caption-filter")
                            .flex_1()
                            .h(px(size))
                            .px(px(9.))
                            .rounded(px(6.))
                            .bg(BAR)
                            .border_2()
                            .border_color(move || {
                                if focused(Focus::Search) {
                                    ACCENT.rgba()
                                } else {
                                    transparent()
                                }
                            })
                            .placeholder("搜索字幕")
                            .placeholder_color(Hsla::from(MUTED.rgba()))
                            .text_size(px(if tv { 16. } else { 14. }))
                            .text_color(PRIMARY)
                            .max_length(96u32)
                            .value(move || reader.query.get())
                            .return_key_type(ReturnKeyType::Search)
                            .on_focus(move || {
                                reader.focus.set(Focus::Search);
                                reader.following.set(false);
                            })
                            .on_change(move |term: &str| self.filter_text(term, false))
                            .on_submit(move |term: &str| self.filter_text(term, true)),
                    )
                    .child((self.shell.clipboard && !tv).then(|| {
                        crate::kit::controls::sized_icon_button(
                            ctx,
                            COPY,
                            "复制全部字幕",
                            size,
                            || false,
                            || false,
                            move || {
                                if let Some(doc) = self.transcript() {
                                    let body = doc
                                        .lines()
                                        .iter()
                                        .map(|line| line.text.as_str())
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    self.copy_text(body, false, "已复制全部字幕");
                                }
                            },
                        )
                        .test_id("caption-copy-all")
                    }))
                    .child(
                        crate::kit::controls::sized_icon_button(
                            self.shell.ui_ctx,
                            HISTORY,
                            "清除筛选并跟随播放",
                            size,
                            move || focused(Focus::Follow),
                            move || reader.following.get(),
                            move || self.follow_playback(),
                        )
                        .test_id("caption-follow"),
                    ),
            )
            .child(view().px(px(15.)).pb(px(8.)).flex_none().child(label(
                move || {
                    if reader.pending.get() {
                        "正在搜索…".to_string()
                    } else if reader
                        .results
                        .with(|v| v.as_ref().is_some_and(|v| v.is_empty()))
                    {
                        "没有匹配的字幕".to_string()
                    } else if reader.results.with(Option::is_some) {
                        format!("匹配 {} 条", self.count_lines())
                    } else if reader.following.get() {
                        format!("{} 条字幕 · 跟随播放", self.count_lines())
                    } else {
                        format!("{} 条字幕", self.count_lines())
                    }
                },
                if tv { 15. } else { 13. },
                MUTED,
            )))
            .child(
                list(
                    move || self.count_lines(),
                    move |at| {
                        let index = move || reader.resolve(at.index());
                        let stamp = move || {
                            self.transcript()?
                                .start(index()?, self.captions.delay.get())
                        };
                        let value = move || {
                            self.transcript()?
                                .lines()
                                .get(index()?)
                                .map(|l| l.text.clone())
                        };
                        let current = move || active.get().is_some_and(|i| index() == Some(i));
                        view()
                            .w_full()
                            .p(px(10.))
                            .rounded(px(6.))
                            .gap(px(4.))
                            .bind_test_id(move || format!("caption-line-{}", at.index()))
                            .role(AccessibilityRole::Button)
                            .label(move || {
                                format!(
                                    "{}，{}",
                                    clock(stamp().unwrap_or_default() / 1000),
                                    value().unwrap_or_default()
                                )
                            })
                            .accessibility_state(move || selection(current()))
                            .border_2()
                            .border_color(move || {
                                if focused(Focus::Row(at.index())) {
                                    ACCENT.rgba()
                                } else {
                                    transparent()
                                }
                            })
                            .bg(move || {
                                if current() {
                                    ACTIVE.rgba()
                                } else {
                                    transparent()
                                }
                            })
                            .when(self.shell.clipboard && !tv, |v| {
                                v.on_long_press(move || {
                                    if let Some(line) = value() {
                                        self.copy_text(line, false, "已复制本行字幕");
                                    }
                                })
                            })
                            .hover(|v| v.bg(RAISED))
                            .active(|v| v.opacity(0.7))
                            .on_press(move || {
                                self.shell.keys.set(false);
                                self.jump_to_line(at.index());
                            })
                            .child(label(
                                move || clock(stamp().unwrap_or_default() / 1000),
                                if tv { 15. } else { 13. },
                                ACCENT,
                            ))
                            .child(
                                text(move || value().unwrap_or_default())
                                    .text_size(px(if tv { 18. } else { 15. }))
                                    .text_color(PRIMARY),
                            )
                    },
                )
                .flex_1()
                .element_ref(&reader.list)
                .keyboard_taps(KeyboardTaps::Handled)
                .content_padding(px(5.))
                .estimated_item_size(px(if tv { 85. } else { 76. }))
                .key_at(move |i| reader.resolve(i))
                .on_scroll_drag_start(move |_: &Point<Points>| {
                    reader.following.set(false);
                    self.shell.keys.set(false);
                }),
            )
    }
}
