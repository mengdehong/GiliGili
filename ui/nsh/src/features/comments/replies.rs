mod phone;
use crate::features::rich::Links;
use app_core::links::CommentAnchor;
use mobile_client::rich::{self, Prose};
use std::{
    num::{NonZeroU32, NonZeroU64},
    sync::Arc,
};

use app_core::comments::{Comment, Sort};
use mobile_client::replies::{Location, Thread, Topic};

use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Tool(usize),
    Root,
    Row(NonZeroU64),
}

#[derive(Clone, Copy)]
struct Request {
    page: NonZeroU32,
    reset: bool,
}

struct Full {
    row: Arc<Comment>,
    body: Prose,
    photos: Vec<rich::Picture>,
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    shell: Shell,
    display: Stored<mobile_client::replies::Display>,
    sent: Signal<app_core::history::SentComments>,
    topic: Topic,
    root_id: NonZeroU64,
    editor: Stored<Option<super::Discussion>>,
    root: Signal<Comment>,
    thread: Stored<Option<Thread>>,
    rows: Signal<Vec<Comment>>,
    sort: Signal<Sort>,
    previous: Signal<Option<NonZeroU32>>,
    next: Signal<Option<NonZeroU32>>,
    focus: Signal<Focus>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
    pending: Stored<Request>,
    request: Task,
    list: ElementRef,
    expanded: Signal<Option<Arc<Full>>>,
    format: Task,
    links: Links,
    only_text: bool,
    target: Option<NonZeroU64>,
    location: Signal<Location>,
    reader: ElementRef,
    scroll: Stored<ScrollEvent>,
    closed: Signal<bool>,
    epoch: u64,
}

impl Panel {
    pub(super) fn new(
        discussion: super::Discussion,
        topic: Topic,
        parent: Arc<Comment>,
        target: Option<NonZeroU64>,
    ) -> Self {
        let shell = discussion.shell;
        let only_text = target.is_none() && parent.root.is_none() && parent.reply_count == 0;
        let this = Self {
            shell,
            sent: discussion.sent,
            display: discussion.display,
            topic,
            root_id: parent.root.unwrap_or(parent.id),
            editor: stored(None),
            root: signal((*parent).clone()),
            thread: stored(None),
            rows: signal(Vec::new()),
            sort: signal(Sort::New),
            previous: signal(None),
            next: signal(None),
            focus: signal(Focus::Root),
            loading: signal(false),
            error: signal(None),
            pending: stored(Request {
                page: NonZeroU32::MIN,
                reset: true,
            }),
            request: Task::new(),
            list: element_ref(),
            expanded: signal_with(None, SignalEquals::Never),
            format: Task::new(),
            links: discussion.links,
            only_text,
            target,
            location: signal(Location::Ordinary),
            reader: element_ref(),
            scroll: stored(ScrollEvent::default()),
            closed: signal(false),
            epoch: shell.identity_epoch.get_untracked(),
        };
        effect(move || {
            if this.shell.identity_epoch.get() != this.epoch {
                this.request.cancel();
                this.loading.set(false);
                this.error
                    .set(Some("评论账号已变更，请关闭后重新打开回复".into()));
            } else if lifecycle() == Lifecycle::Background && this.loading.get_untracked() {
                this.request.cancel();
                this.loading.set(false);
                this.error.set(Some("读取已暂停，可重试继续".into()));
            }
        });
        if only_text || parent.root.is_some_and(|root| root != parent.id) {
            this.expand((*parent).clone());
        }
        if !only_text {
            this.fetch(Request {
                page: NonZeroU32::MIN,
                reset: true,
            });
        }
        this
    }

    pub(super) fn anchor(self) -> CommentAnchor {
        let id = self
            .expanded
            .with_untracked(|f| f.as_ref().map(|f| f.row.id))
            .unwrap_or_else(|| match self.focus.get_untracked() {
                Focus::Row(id) => id,
                _ => self.root_id,
            });
        CommentAnchor {
            id,
            root: Some(self.root_id),
        }
    }

    pub(super) fn cancel(self) {
        self.format.cancel();
        self.closed.set(true);
        self.request.cancel();
        self.loading.set(false);
    }

    fn fetch(self, request: Request) {
        if self.loading.get_untracked()
            || self.closed.get_untracked()
            || lifecycle() == Lifecycle::Background
        {
            return;
        }
        if self.shell.identity_epoch.get_untracked() != self.epoch {
            self.error
                .set(Some("评论账号已变更，请关闭后重新打开回复".into()));
            return;
        }
        self.pending.replace(request);
        let looking = request.reset
            || (self.location.get_untracked() == Location::More
                && self.next.get_untracked() == Some(request.page));
        let target = self.target.filter(|_| looking);
        self.loading.set(true);
        self.error.set(None);
        let display = self.display.get();
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| display.replies(app, self.topic, self.root_id, request.page, target),
            move |result| {
                self.loading.set(false);
                if self.closed.get_untracked()
                    || self.shell.identity_epoch.get_untracked() != self.epoch
                {
                    return;
                }
                match result {
                    Err(error) => self.error.set(Some(describe(&error))),
                    Ok(batch) => {
                        super::Discussion::observe(
                            self.sent,
                            self.topic,
                            Vec::new(),
                            batch.pages.iter().flat_map(|(_, page)| page.items.iter()),
                        );
                        let incoming = batch
                            .pages
                            .iter()
                            .flat_map(|(_, page)| page.items.iter().map(|row| row.id))
                            .collect::<Vec<_>>();
                        let reveal_incoming = !request.reset
                            && matches!(self.focus.get_untracked(), Focus::Tool(2 | 4));
                        let result = self.thread.with(|thread| {
                            for (number, replies) in batch.pages {
                                if (request.reset && number == request.page) || thread.is_none() {
                                    *thread = Some(Thread::new(number, replies)?);
                                } else if let Some(thread) = thread {
                                    thread.receive(number, replies)?;
                                }
                            }
                            Ok::<_, RequestError>(())
                        });
                        match result {
                            Err(error) => self.error.set(Some(describe(&error))),
                            Ok(()) => {
                                self.rebuild();
                                self.location.set(batch.location);
                                if let Some(error) = batch.paused
                                    && let Some(page) = self.next.get_untracked()
                                {
                                    self.pending.replace(Request { page, reset: false });
                                    self.error.set(Some(describe(&error)));
                                    self.focus.set(Focus::Tool(3));
                                } else if let Location::Found(id) = batch.location {
                                    self.focus.set(Focus::Row(id));
                                    self.reveal();
                                } else if batch.location == Location::More {
                                    self.focus.set(Focus::Tool(4));
                                } else if reveal_incoming
                                    && let Some(id) = self.rows.with(|rows| {
                                        rows.iter()
                                            .find(|row| incoming.contains(&row.id))
                                            .map(|row| row.id)
                                    })
                                {
                                    self.focus.set(Focus::Row(id));
                                    self.reveal();
                                }
                            }
                        }
                    }
                }
            },
        );
    }

    fn rebuild(self) {
        let focus = self.focus.get_untracked();
        let old_index = if let Focus::Row(id) = focus {
            self.rows
                .with(|rows| rows.iter().position(|row| row.id == id))
                .unwrap_or(0)
        } else {
            0
        };
        let Some((root, rows, previous, next)) = self.thread.with(|thread| {
            thread.as_ref().map(|thread| {
                (
                    thread.root().clone(),
                    thread.rows(self.sort.get_untracked()),
                    thread.previous(),
                    thread.next(),
                )
            })
        }) else {
            return;
        };
        if let Focus::Row(id) = focus
            && !rows.iter().any(|row| row.id == id)
        {
            self.focus.set(
                rows.get(old_index.min(rows.len().saturating_sub(1)))
                    .map_or(Focus::Root, |row| Focus::Row(row.id)),
            );
        }
        self.root.set(root);
        self.rows.set(rows);
        self.previous.set(previous);
        self.next.set(next);
        self.reveal();
    }

    fn reveal(self) {
        if self.focus.get_untracked() == Focus::Root && self.editor.get().is_some() {
            self.list.scroll_to_offset(px(0.), false);
        }
        if let Focus::Row(id) = self.focus.get_untracked()
            && let Some(index) = self
                .rows
                .with(|rows| rows.iter().position(|row| row.id == id))
        {
            self.list
                .scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
        }
    }

    fn sorted(self) {
        self.sort.update(|sort| {
            *sort = if *sort == Sort::New {
                Sort::Hot
            } else {
                Sort::New
            }
        });
        self.rebuild();
    }

    fn tool(self, tool: usize, close: impl Fn()) {
        match tool {
            0 => {
                self.cancel();
                close();
            }
            1 => self.sorted(),
            2 => {
                if let Some(page) = self.previous.get_untracked() {
                    self.fetch(Request { page, reset: false });
                }
            }
            4 => {
                if let Some(page) = self.next.get_untracked() {
                    self.fetch(Request { page, reset: false });
                }
            }
            3 => self.fetch(if self.error.get_untracked().is_some() {
                self.pending.get()
            } else {
                Request {
                    page: NonZeroU32::MIN,
                    reset: true,
                }
            }),
            _ => {}
        }
    }

    pub(super) fn key(self, key: &str, close: impl Fn() + Copy + 'static) {
        if self.closed.get_untracked() || lifecycle() == Lifecycle::Background {
            return;
        }
        self.shell.keys.set(true);
        if key == "back" {
            if self.expanded.get_untracked().is_some() && !self.only_text {
                self.collapse();
            } else {
                self.cancel();
                close();
            }
            return;
        }
        if let Some(full) = self.expanded.get_untracked() {
            match key {
                "ok" | "right" | "menu" => {
                    if !self.choices(&full) {
                        self.key("back", close);
                    }
                }
                "left" => self.key("back", close),
                "up" | "down" | "pageUp" | "pageDown" => {
                    let event = self.scroll.get();
                    let step = if key.starts_with("page") {
                        (event.size.height.0 * 0.8).max(85.)
                    } else {
                        85.
                    };
                    let delta = if matches!(key, "down" | "pageDown") {
                        step
                    } else {
                        -step
                    };
                    self.reader
                        .scroll_to_offset(px((event.offset.y.0 + delta).max(0.)), true);
                }
                _ => {}
            }
            return;
        }
        let rows = self.rows.get_untracked();
        let current = self.focus.get_untracked();
        let next = match (current, key) {
            (Focus::Tool(tool), "ok") => {
                self.tool(tool, close);
                return;
            }
            (Focus::Tool(tool), "left") => {
                Focus::Tool(tool.saturating_sub(1).max(if tool >= 2 { 2 } else { 0 }))
            }
            (Focus::Tool(tool), "right") => {
                Focus::Tool((tool + 1).min(if tool >= 2 { 4 } else { 1 }))
            }
            (Focus::Tool(tool), "up") if tool >= 2 => {
                rows.last().map_or(Focus::Root, |row| Focus::Row(row.id))
            }
            (Focus::Tool(tool), "down") if tool < 2 => Focus::Root,
            (Focus::Tool(_), "down") if let Some(discussion) = self.editor.get() => {
                discussion.focus_editor(true);
                return;
            }
            (Focus::Root, "up") => Focus::Tool(0),
            (Focus::Root, "down" | "pageDown") => rows
                .first()
                .map_or(Focus::Tool(4), |row| Focus::Row(row.id)),
            (Focus::Root, "ok") => {
                self.expand(self.root.get_untracked());
                return;
            }
            (Focus::Row(id), "ok") => {
                if let Some(row) = rows.iter().find(|row| row.id == id) {
                    self.expand(row.clone());
                }
                return;
            }
            (Focus::Row(id), "up" | "down" | "pageUp" | "pageDown") => {
                let index = rows.iter().position(|row| row.id == id).unwrap_or(0);
                let forward = matches!(key, "down" | "pageDown");
                let step = if key.starts_with("page") { 5 } else { 1 };
                if !forward && index == 0 {
                    Focus::Root
                } else if forward && index + 1 >= rows.len() {
                    Focus::Tool(4)
                } else {
                    let index = if forward {
                        (index + step).min(rows.len().saturating_sub(1))
                    } else {
                        index.saturating_sub(step)
                    };
                    rows.get(index)
                        .map_or(Focus::Root, |row| Focus::Row(row.id))
                }
            }
            (_, "left") => Focus::Tool(2),
            (_, "right") => Focus::Tool(4),
            (_, "menu") => {
                self.tool(3, close);
                return;
            }
            _ => return,
        };
        self.focus.set(next);
        self.reveal();
    }

    fn collapse(self) {
        self.format.cancel();
        self.expanded.set(None);
    }

    fn expand(self, row: Comment) {
        self.scroll.replace(ScrollEvent::default());
        let row = Arc::new(row);
        self.expanded.set(Some(Arc::new(Full {
            body: Prose::plain(&row.message),
            photos: rich::pictures(&row),
            row: row.clone(),
        })));
        let timestamps = self.topic.supports_timestamps();
        let follow = self.links.follow;
        self.shell.load(
            self.format,
            Priority::Interactive,
            move |_| {
                Ok(Arc::new(Full {
                    body: Prose::comment(&row, timestamps, follow),
                    photos: rich::pictures(&row),
                    row,
                }))
            },
            move |done| {
                if let Ok(ready) = done
                    && self.shell.identity_epoch.get_untracked() == self.epoch
                {
                    self.expanded.set(Some(ready));
                }
            },
        );
    }

    fn choices(self, full: &Full) -> bool {
        let author = &full.row.author;
        self.links.menu(
            &full.body,
            author.id.map(|id| (id, author.name.as_str())),
            &full.photos,
        )
    }

    fn focused(self, focus: Focus) -> bool {
        kit::focus::shows_focus(
            self.shell.policy(),
            self.focus.get() == focus && self.expanded.get().is_none(),
        )
    }

    fn button(
        self,
        title: impl IntoReactive<SharedString>,
        label_text: &'static str,
        tool: usize,
        close: impl Fn() + Copy + 'static,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let base = view()
            .h(move || px(tokens::ControlScale::for_distance(ctx.get().distance).button))
            .px(px(tokens::space::MD))
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(label_text)
            .on_press(move || {
                self.shell.note_touch_input();
                self.focus.set(Focus::Tool(tool));
                self.tool(tool, close);
            })
            .child(
                text(title)
                    .text_size(
                        move || px(tokens::TypeScale::for_distance(ctx.get().distance).label),
                    )
                    .text_color(rgb(tokens::INK))
                    .number_of_lines(1),
            );
        kit::focus::focus_chrome(
            base,
            ctx,
            move || self.focus.get() == Focus::Tool(tool) && self.expanded.get().is_none(),
            || false,
            tokens::radius::MD,
        )
    }

    pub(super) fn editor(
        self,
        discussion: super::Discussion,
        login: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        self.editor.replace(Some(discussion));
        when(
            move || self.expanded.get().is_none(),
            move || discussion.composer(Some(self.root_id), login),
        )
    }

    pub(super) fn view(self, close: impl Fn() + Copy + 'static) -> View {
        let empty = computed(move || self.rows.with(Vec::is_empty));
        let workspace = self.editor.get().is_some();
        let root = move || {
            view()
                .flex_col()
                .p(px(tokens::space::MD))
                .mx(px(tokens::space::XS))
                .mt(px(tokens::space::XS))
                .gap(px(tokens::space::SM - 2.))
                .flex_none()
                .rounded(px(tokens::radius::MD))
                .bg(move || {
                    if self.focused(Focus::Root) {
                        rgb(tokens::FOCUS_FILL)
                    } else {
                        rgb(tokens::SURFACE)
                    }
                })
                .border(move || px(kit::focus::focus_border_width(self.shell.policy())))
                .border_color(move || {
                    if self.focused(Focus::Root) {
                        rgb(tokens::FOCUS_RING)
                    } else {
                        transparent()
                    }
                })
                .role(AccessibilityRole::Button)
                .label("展开原评论")
                .on_press(move || {
                    self.shell.note_touch_input();
                    self.focus.set(Focus::Root);
                    self.expand(self.root.get_untracked());
                })
                .child(label(
                    move || self.root.get().author.name,
                    if self.shell.tv { 17. } else { 14. },
                    ACCENT,
                ))
                .child(dynamic(move || {
                    let row = self.root.get();
                    let body = self
                        .links
                        .comment_text(&row, if self.shell.tv { 18. } else { 15. });
                    if row.folded || row.pictures.is_empty() {
                        body
                    } else {
                        body.child(text(format!("  ·  {} 张图片", row.pictures.len())))
                    }
                    .number_of_lines(3)
                }))
        };

        view()
            .size_full()
            .bg(rgb(BG))
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .accessibility_elements_hidden(move || self.expanded.get().is_some())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .bg(rgb(BAR))
                            .flex_none()
                            .child(self.button("返回", "返回评论", 0, close))
                            .child(label(
                                move || format!("{} 条回复", number(self.root.get().reply_count)),
                                if self.shell.tv { 19. } else { 16. },
                                PRIMARY,
                            ))
                            .child(self.button(
                                move || {
                                    if self.sort.get() == Sort::Hot {
                                        "热度"
                                    } else {
                                        "时间"
                                    }
                                },
                                "切换已加载回复排序",
                                1,
                                close,
                            )),
                    )
                    .child((!workspace).then(root))
                    .child((!workspace).then(|| {
                        view().px(px(12.)).py(px(6.)).flex_none().child(label(
                            move || {
                                if self.sort.get() == Sort::Hot {
                                    "按当前已加载回复的热度排序"
                                } else {
                                    "按当前已加载回复的时间排序"
                                }
                            },
                            12.,
                            MUTED,
                        ))
                    }))
                    .child(
                        list(
                            move || self.rows.with(Vec::len),
                            move |at| {
                                let row = move || list_item(self.rows, at);
                                // Consistent rounded focus rings on sub-replies (#9 fix).
                                view()
                                    .flex_col()
                                    .p(px(tokens::space::MD))
                                    .gap(px(tokens::space::SM - 1.))
                                    .rounded(px(tokens::radius::MD))
                                    .border(move || {
                                        px(kit::focus::focus_border_width(self.shell.policy()))
                                    })
                                    .border_color(move || {
                                        if row().is_some_and(|row| self.focused(Focus::Row(row.id)))
                                        {
                                            rgb(tokens::FOCUS_RING)
                                        } else {
                                            transparent()
                                        }
                                    })
                                    .bg(move || {
                                        if row().is_some_and(|row| self.focused(Focus::Row(row.id)))
                                        {
                                            rgb(tokens::FOCUS_FILL)
                                        } else {
                                            rgb(tokens::SURFACE)
                                        }
                                    })
                                    .role(AccessibilityRole::Button)
                                    .label(move || {
                                        row().map_or_else(String::new, |row| {
                                            format!("{}，{}", row.author.name, row.message)
                                        })
                                    })
                                    .accessibility_state(move || {
                                        selection(
                                            row().is_some_and(|r| self.focused(Focus::Row(r.id))),
                                        )
                                    })
                                    .on_press(move || {
                                        if let Some(row) = row() {
                                            self.shell.note_touch_input();
                                            self.focus.set(Focus::Row(row.id));
                                            self.expand(row);
                                        }
                                    })
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                label(
                                                    move || {
                                                        row().map_or_else(String::new, |row| {
                                                            if self.location.get()
                                                                == Location::Found(row.id)
                                                            {
                                                                format!(
                                                                    "指定回复  ·  {}",
                                                                    row.author.name
                                                                )
                                                            } else {
                                                                row.author.name
                                                            }
                                                        })
                                                    },
                                                    if self.shell.tv { 17. } else { 14. },
                                                    ACCENT,
                                                )
                                                .flex_1(),
                                            )
                                            .child(label(
                                                move || {
                                                    row().map_or_else(String::new, |row| {
                                                        format!("{} 赞", number(row.likes))
                                                    })
                                                },
                                                12.,
                                                MUTED,
                                            )),
                                    )
                                    .child(dynamic(move || {
                                        let row = row()?;
                                        Some(
                                            self.links
                                                .comment_text(
                                                    &row,
                                                    if self.shell.tv { 18. } else { 15. },
                                                )
                                                .number_of_lines(
                                                    self.display
                                                        .with(|d| u32::from(d.prefs.fold_lines)),
                                                ),
                                        )
                                    }))
                                    .child(when(
                                        move || {
                                            row().is_some_and(|row| {
                                                row.message.chars().count() > 80
                                                    || row.message.lines().count() > 6
                                                    || !row.pictures.is_empty()
                                            })
                                        },
                                        || label("查看全文  ›", 14., ACCENT),
                                    ))
                            },
                        )
                        .when(workspace, |l| l.header(root()))
                        .element_ref(&self.list)
                        .flex_1()
                        .estimated_item_size(px(150.))
                        .content_padding(px(4.))
                        .key_at(move |index| {
                            self.rows.with(|rows| rows.get(index).map(|row| row.id))
                        })
                        .on_scroll_drag_start(move |_: &Point<Points>| self.shell.keys.set(false)),
                    )
                    .child(when(
                        move || {
                            !workspace
                                || self.loading.get()
                                || self.error.get().is_some()
                                || empty.get()
                                || self.location.get() != Location::Ordinary
                        },
                        move || {
                            view()
                                .flex_none()
                                .px(px(12.))
                                .py(px(if workspace { 6. } else { 8. }))
                                .child(label(
                                    move || {
                                        if self.loading.get() {
                                            "正在加载回复…".into()
                                        } else if let Some(error) = self.error.get() {
                                            error
                                        } else if self.location.get() == Location::More {
                                            "本批次未找到，可继续定位".into()
                                        } else if self.location.get() == Location::Missing {
                                            "无法找到指定回复".into()
                                        } else if empty.get() {
                                            "暂无子回复".into()
                                        } else {
                                            format!("已加载 {} 条", self.rows.with(Vec::len))
                                        }
                                    },
                                    13.,
                                    MUTED,
                                ))
                        },
                    ))
                    .child(
                        view()
                            .flex_row()
                            .justify_between()
                            .bg(rgb(BAR))
                            .flex_none()
                            .child(self.button(
                                move || {
                                    if self.previous.get().is_some() {
                                        "更早"
                                    } else {
                                        "已到开头"
                                    }
                                },
                                "读取更早回复",
                                2,
                                close,
                            ))
                            .child(self.button(
                                move || {
                                    if self.error.get().is_some() {
                                        "重试"
                                    } else {
                                        "刷新"
                                    }
                                },
                                "重试或刷新回复",
                                3,
                                close,
                            ))
                            .child(self.button(
                                move || {
                                    if self.location.get() == Location::More {
                                        "继续定位"
                                    } else if self.next.get().is_some() {
                                        "更多"
                                    } else {
                                        "没有更多"
                                    }
                                },
                                "读取更多回复",
                                4,
                                close,
                            )),
                    ),
            )
            .child(dynamic(move || {
                self.expanded
                    .get()
                    .map(|full| self.full_text(full, close, false))
            }))
    }

    fn full_text(self, full: Arc<Full>, close: impl Fn() + Copy + 'static, phone: bool) -> View {
        let row = &full.row;
        let tv = self.shell.tv;
        let font = if tv { 19. } else { 16. };
        let has_menu = !full.photos.is_empty()
            || !full.body.choices.is_empty()
            || (self.links.follow && row.author.id.is_some());
        let menu = full.clone();
        let mut meta = vec![];
        let badges = super::badges(row);
        if !badges.is_empty() {
            meta.push(badges)
        }
        let date = rich::posted(row.posted_at);
        if !date.is_empty() {
            meta.push(date);
        }
        if !phone || row.likes > 0 {
            meta.push(format!("{} 赞", number(row.likes)));
        }
        if row.author_liked {
            meta.push("UP 主觉得很赞".into());
        }
        view()
            .test_id("full-comment")
            .absolute()
            .inset_0()
            .bg(rgb(BG))
            .flex_col()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(5.))
                    .bg(rgb(BAR))
                    .flex_none()
                    .child(label(row.author.name.clone(), font, ACCENT).flex_1())
                    .child(has_menu.then(|| {
                        view()
                            .h(px(46.))
                            .px(px(7.))
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label("相关内容")
                            .test_id("comment-links")
                            .border_1()
                            .rounded(px(7.))
                            .border_color(move || {
                                if self.shell.keys.get() {
                                    rgb(ACCENT)
                                } else {
                                    transparent()
                                }
                            })
                            .on_press(move || {
                                self.choices(&menu);
                            })
                            .child(label("相关内容", font - 1., PRIMARY))
                    }))
                    .child(crate::kit::controls::sized_icon_button(
                        self.shell.ui_ctx,
                        CLOSE,
                        "关闭全文",
                        44.,
                        move || !has_menu,
                        || false,
                        move || self.key("back", close),
                    )),
            )
            .child(
                scroll()
                    .element_ref(&self.reader)
                    .flex_1()
                    .on_scroll(move |event: &ScrollEvent| {
                        self.scroll.replace(*event);
                    })
                    .child(
                        view()
                            .p(px(14.))
                            .gap(px(12.))
                            .child(label(meta.join("  ·  "), font - 2., MUTED))
                            .child(self.links.prose(&full.body, font + 1.))
                            .child((!full.photos.is_empty()).then(|| {
                                self.links
                                    .gallery_grid(&full.photos, if tv { 105. } else { 91. })
                            })),
                    ),
            )
    }
}
