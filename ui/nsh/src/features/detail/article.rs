//! Native document reader. Paragraphs and pictures are virtual rows. On wide
//! screens, discussion and the document have independent scroll positions.
use app_core::article::TextKind;
use mobile_client::article::{self as service, Block, Document, Run};
use mobile_client::catalog::engagement;
use ui_nsh_widgets::{article as reader, rich_text::Run as RichRun};

use super::*;
use crate::picker::{Choice, Picker};

#[derive(Clone)]
pub(super) struct Location {
    pub document: Arc<Document>,
    top: usize,
    scale: usize,
}

impl Location {
    pub(super) fn start(document: Arc<Document>) -> Self {
        Self {
            document,
            top: 0,
            scale: 1,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Body,
    Toolbar(usize),
    Discussion(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Unfollow,
    Scale,
    Contents,
}

#[derive(Clone, Copy)]
enum Entry {
    Cancel,
    Unfollow,
    Scale(usize),
    Author,
    Copy,
    Web,
    Post,
    Section(usize),
    Link(usize),
    Pictures,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Inline {
    Link(usize),
    Picture(usize),
}

// Retain the existing embedded video shortcut. With several visible pictures,
// highlight the one closest to the middle of the visible rows.
fn visible_media(blocks: &[Block], first: usize, last: usize) -> Option<Inline> {
    let middle = first.midpoint(last);
    let mut image = None;
    let mut distance = usize::MAX;
    for row in first.max(1)..=last.min(blocks.len()) {
        match &blocks[row - 1] {
            Block::Repost(items) => {
                if let Some(media) = visible_media(items, 1, items.len()) {
                    return Some(media);
                }
            }
            Block::Media { reference, .. } => return Some(Inline::Link(*reference)),
            Block::Album(range) if row.abs_diff(middle) < distance => {
                image = Some(Inline::Picture(range.start));
                distance = row.abs_diff(middle);
            }
            Block::Image(i) if row.abs_diff(middle) < distance => {
                image = Some(Inline::Picture(*i));
                distance = row.abs_diff(middle);
            }
            _ => {}
        }
    }
    image
}

const ZOOM: [f32; 5] = [0.88, 1., 1.13, 1.28, 1.5];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Relation {
    Hidden,
    Guest,
    Loading,
    Failed,
    Ready(engagement::Follow),
}

#[derive(Clone, Copy)]
struct Reader {
    shell: Shell,
    nav: Navigation,
    grid_link: GridLink,
    document: Stored<Arc<Document>>,
    scale: Signal<usize>,
    list: ElementRef,
    scroll: Stored<ScrollEvent>,
    top: Stored<usize>,
    progress: Signal<u8>,
    visible_media: Signal<Option<Inline>>,
    focus: Signal<Focus>,
    picker: Picker,
    menu: Signal<Option<Menu>>,
    entries: Stored<Vec<Entry>>,
    working: Signal<bool>,
    following: Signal<Relation>,
    follow_read: Task,
    feedback: Signal<String>,
    links: rich::Links,
    comments: Signal<bool>,
    discussion: Discussion,
    panel: ElementRef,
}

pub(super) fn page(
    shell: Shell,
    source: service::Source,
    nav: Navigation,
    grid_link: GridLink,
    restored: Option<Location>,
) -> View {
    let state = signal_with(None, SignalEquals::Never);
    let job = Task::new();
    let load = move || {
        state.set(None);
        let filters = shell.preferences.with_untracked(|p| p.dynamics.clone());
        shell.load(
            job,
            Priority::Interactive,
            move |app| service::read_filtered(app, source, &filters),
            move |result| {
                state.set(Some(result.map(Location::start).map_err(|e| {
                    log::warn!("article: {}", e.diagnostic());
                    let retry = e.can_retry();
                    (describe(&e), retry)
                })));
            },
        );
    };
    if let Some(saved) = restored {
        state.set(Some(Ok(saved)));
    } else {
        spawn(async move { load() });
    }
    let active = move || state.with_untracked(|s| matches!(s, Some(Ok(_))));
    on_back_press(move || {
        if active() {
            return false;
        }
        nav.pop();
        true
    });
    on_host_event("giligili.key", move |value| {
        if !active() {
            match value.as_str() {
                Some("back") => nav.pop(),
                Some("ok") => match state.get_untracked() {
                    Some(Err((_, true))) => load(),
                    Some(Err((_, false))) => nav.pop(),
                    _ => {}
                },
                _ => {}
            }
        }
    });
    crate::kit::transition::page(shell.ui_ctx)
        .test_id("article")
        .absolute()
        .inset_0()
        .bg(BG)
        .child(dynamic(move || match state.get() {
            Some(Ok(saved)) => untracked(|| Reader::new(shell, nav, grid_link, saved).render()),
            pending => view()
                .flex_1()
                .pt(move || safe_area().top)
                .child(crate::kit::controls::sized_icon_button(
                    shell.ui_ctx,
                    BACK,
                    "返回",
                    50.,
                    || false,
                    || false,
                    move || nav.pop(),
                ))
                .child(match pending {
                    Some(Err((reason, true))) => Notice::Error
                        .action(shell.ui_ctx, reason, "重试", || true, load)
                        .into_element(),
                    Some(Err((reason, false))) => Notice::Error
                        .action(shell.ui_ctx, reason, "返回", || true, move || nav.pop())
                        .into_element(),
                    _ => Notice::Loading
                        .panel(shell.ui_ctx, "正在读取图文", None)
                        .into_element(),
                }),
        }))
}

impl Reader {
    fn new(shell: Shell, nav: Navigation, grid_link: GridLink, location: Location) -> Self {
        let document = stored(location.document);
        let links = rich::Links::new(shell, true, || {});
        let this = Self {
            shell,
            nav,
            grid_link,
            document,
            scale: signal(location.scale),
            list: element_ref(),
            scroll: stored(ScrollEvent::default()),
            top: stored(location.top),
            progress: signal(0),
            visible_media: signal(None),
            focus: signal(Focus::Body),
            picker: Picker::for_shell(shell),
            menu: signal(None),
            entries: stored(vec![]),
            working: signal(false),
            following: signal(Relation::Hidden),
            follow_read: Task::new(),
            feedback: signal(String::new()),
            links,
            comments: signal(false),
            discussion: Discussion::new(shell, document.get().topic, links),
            panel: element_ref(),
        };
        if !shell.tv && shell.secure_storage && document.get().author.is_some() {
            effect(move || {
                shell.identity_epoch.get();
                untracked(move || this.load_follow());
            });
        }
        if shell.incoming {
            nav.article_departure(move || this.location());
        }
        if let Some(anchor) = document.get().source.anchor {
            this.discussion.anchor.replace(Some(anchor));
            this.toggle_comments();
        } else if !shell.tv && document.get().topic.is_some() {
            this.comments.set(true);
            this.discussion.show();
        }
        links.bind(move |action| {
            if let mobile_client::rich::Action::Open(target) = action {
                this.follow(target)
            }
        });
        on_back_press(move || {
            this.key("back");
            true
        });
        on_host_event("giligili.key", move |key| {
            if let Some(key) = key.as_str() {
                this.shell.keys.set(true);
                this.key(key);
            }
        });
        this
    }

    fn location(self) -> Location {
        Location {
            document: self.document.get(),
            top: self.top.get(),
            scale: self.scale.get_untracked(),
        }
    }

    fn follow(self, target: Target) {
        let here = self.location();
        if target == Target::Reading(here.document.source) {
            self.go_to(0);
            return;
        }
        self.nav.follow_article(here, target, self.grid_link);
    }

    fn go_to(self, index: usize) {
        if self.shell.tv {
            self.comments.set(false);
        }
        self.focus.set(Focus::Body);
        self.body_list()
            .scroll_to_index(index as u32, Percentage(0.), px(0.), false);
    }

    fn show_picture(self, index: usize) {
        let doc = self.document.get();
        self.links.pictures(doc.body.images.clone(), index);
    }

    fn open_menu(self, menu: Menu) {
        let doc = self.document.get();
        let mut items = Vec::new();
        let mut entries = Vec::new();
        let mut add = |entry, label: String, description: &str, active| {
            items.push(Choice::new(label, description, active));
            entries.push(entry);
        };
        let title = match menu {
            Menu::Unfollow => {
                add(Entry::Cancel, "取消".into(), "", false);
                add(Entry::Unfollow, "取消关注".into(), "", false);
                "取消关注这位 UP 主？"
            }
            Menu::Scale => {
                for (i, scale) in ZOOM.iter().enumerate() {
                    add(
                        Entry::Scale(i),
                        format!("{:.0}%", 100. * scale),
                        "",
                        self.scale.get_untracked() == i,
                    );
                }
                "正文字号"
            }
            Menu::Contents => {
                add(Entry::Section(0), "回到开头".into(), "", false);
                if let Some(author) = &doc.author {
                    add(Entry::Author, author.name.clone(), "作者主页", false);
                }
                if !self.shell.tv {
                    if self.shell.clipboard {
                        add(Entry::Copy, "复制链接".into(), "", false);
                    }
                    add(Entry::Web, "网页打开".into(), "", false);
                    if doc.source.as_post() != doc.source {
                        add(Entry::Post, "查看动态".into(), "", false);
                    }
                }
                if !doc.body.images.is_empty() {
                    add(
                        Entry::Pictures,
                        format!("查看图片  ·  {} 张", doc.body.images.len()),
                        "",
                        false,
                    );
                }
                for (index, label) in &doc.body.headings {
                    add(Entry::Section(index + 1), label.clone(), "章节", false);
                }
                for (i, reference) in doc.body.references.iter().enumerate() {
                    let label = if reference.label.is_empty() {
                        format!("链接 {}", i + 1)
                    } else {
                        reference.label.clone()
                    };
                    add(Entry::Link(i), label, "站内链接", false);
                }
                "目录与链接"
            }
        };
        self.entries.replace(entries);
        self.picker.set(title, items, None);
        self.menu.set(Some(menu));
    }

    fn choose(self, index: usize) {
        self.menu.set(None);
        let Some(entry) = self.entries.with(|entries| entries.get(index).copied()) else {
            return;
        };
        match entry {
            Entry::Cancel => {}
            Entry::Unfollow => {
                if let Relation::Ready(status) = self.following.get_untracked()
                    && status.following
                {
                    self.change_follow(status)
                }
            }
            Entry::Section(row) => self.go_to(row),
            Entry::Post => self.follow(Target::Reading(self.document.get().source.as_post())),
            Entry::Copy => self.copy_link(),
            Entry::Web => {
                let url = self.document.get().source.url();
                spawn(async move {
                    if !open_url(url.to_string()).await {
                        self.feedback.set("无法打开链接".into());
                    }
                });
            }
            Entry::Author => {
                if let Some(author) = &self.document.get().author {
                    self.follow(Target::Creator(author.id.into()));
                }
            }
            Entry::Scale(value) => {
                let top = self.top.get();
                self.scale.set(value);
                self.focus.set(Focus::Body);
                spawn(async move {
                    next_frame().await;
                    self.go_to(top);
                });
            }
            Entry::Link(i) => self.link(i),
            Entry::Pictures => self.show_picture(0),
        }
    }

    fn link(self, i: usize) {
        if let Some(link) = self.document.get().body.references.get(i) {
            self.follow(link.target.clone());
        }
    }

    fn wide(self) -> bool {
        let ctx = self.shell.policy();
        ctx.detail_two_pane() && (ctx.is_tv() || ctx.viewport.width.0 > ctx.viewport.height.0)
    }

    fn body_list(self) -> ElementRef {
        if !self.shell.tv && self.comments.get_untracked() && !untracked(|| self.wide()) {
            self.panel
        } else {
            self.list
        }
    }

    fn comment_start(self) -> usize {
        self.document.get().body.blocks.len() + 2
    }

    fn toggle_comments(self) {
        if self.document.get().topic.is_none() {
            return;
        }
        if !self.shell.tv && self.comments.get_untracked() {
            self.focus.set(Focus::Discussion(0));
            if !untracked(|| self.wide()) {
                self.panel.scroll_to_index(
                    self.comment_start() as u32,
                    Percentage(0.),
                    px(0.),
                    false,
                );
            } else {
                self.panel.scroll_to_offset(px(0.), false);
            }
        } else if self.comments.get_untracked() {
            self.comments.set(false);
            self.focus.set(Focus::Body);
        } else {
            self.comments.set(true);
            self.focus.set(Focus::Discussion(0));
            self.discussion.show();
        }
    }

    fn activate(self, tool: usize) {
        match tool {
            0 => self.nav.pop(),
            1 => self.open_menu(Menu::Scale),
            2 if !self.document.get().body.headings.is_empty() => self.open_menu(Menu::Contents),
            _ => self.toggle_comments(),
        }
    }

    fn key(self, key: &str) {
        if self.links.key(key) {
            return;
        }
        if self.menu.get_untracked().is_some() {
            self.picker
                .key(key, || self.menu.set(None), |i| self.choose(i));
            return;
        }
        if self.discussion.key(key) {
            return;
        }
        let watching_comments = self.comments.get_untracked();
        if key == "back" {
            if watching_comments && self.shell.tv {
                self.toggle_comments();
            } else {
                self.nav.pop();
            }
            return;
        }
        let doc = self.document.get();
        let last = 1
            + usize::from(!doc.body.headings.is_empty())
            + usize::from(self.shell.tv && doc.topic.is_some());
        let current = self.focus.get_untracked();
        match (current, key) {
            (Focus::Body, "menu") | (Focus::Toolbar(_), "menu")
                if !watching_comments || !self.shell.tv =>
            {
                self.open_menu(Menu::Contents)
            }
            (Focus::Toolbar(i), "left" | "shiftTab") => {
                self.focus.set(Focus::Toolbar(i.saturating_sub(1)))
            }
            (Focus::Toolbar(i), "right" | "tab") => {
                self.focus.set(Focus::Toolbar((i + 1).min(last)))
            }
            (Focus::Toolbar(i), "ok") => self.activate(i),
            (Focus::Toolbar(_), "down") => self.focus.set(if watching_comments {
                Focus::Discussion(0)
            } else {
                Focus::Body
            }),
            (Focus::Discussion(_), "left") if self.shell.tv => self.toggle_comments(),
            (Focus::Discussion(_), "left") => self.focus.set(Focus::Body),
            (Focus::Discussion(_), "menu" | "right") => {
                self.focus.set(Focus::Discussion(0));
                self.discussion.toggle_sort(self.panel);
            }
            (Focus::Discussion(0), "up" | "shiftTab") => self.focus.set(Focus::Toolbar(last)),
            (Focus::Discussion(i), "ok") => {
                if self.discussion.failed.get_untracked() {
                    self.discussion.retry();
                } else {
                    self.discussion.open(i);
                }
            }
            (Focus::Discussion(i), "down" | "up" | "pageUp" | "pageDown" | "tab" | "shiftTab") => {
                let step = if key.starts_with("page") { 5 } else { 1 };
                let at = if matches!(key, "up" | "pageUp" | "shiftTab") {
                    i.saturating_sub(step)
                } else {
                    (i + step).min(self.discussion.len().saturating_sub(1))
                };
                self.focus.set(Focus::Discussion(at));
                let index = if self.body_list() == self.panel {
                    at + self.comment_start() + 1
                } else {
                    at
                };
                self.panel
                    .scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
            }
            (Focus::Body, "ok") => match self.visible_media.get_untracked() {
                Some(Inline::Link(i)) => self.link(i),
                Some(Inline::Picture(i)) => self.show_picture(i),
                None => self.focus.set(Focus::Toolbar(1)),
            },
            (Focus::Body, "tab" | "shiftTab") => self.focus.set(Focus::Toolbar(1)),
            (Focus::Body, "right") if doc.topic.is_some() => self.toggle_comments(),
            (Focus::Body, "left") => self.open_menu(Menu::Contents),
            (Focus::Body, "up" | "down" | "pageUp" | "pageDown") => {
                let scroll = self.scroll.get();
                let forward = matches!(key, "down" | "pageDown");
                if !forward && scroll.offset.y.0 <= 1. {
                    self.focus.set(Focus::Toolbar(1));
                    return;
                }
                let viewport = if scroll.size.height.0 > 0. {
                    scroll.size.height.0
                } else {
                    (window().height.0 - 80.).max(100.)
                };
                let delta = viewport * if key.starts_with("page") { 0.85 } else { 0.48 };
                self.body_list().scroll_to_offset(
                    px((scroll.offset.y.0 + if forward { delta } else { -delta }).max(0.)),
                    true,
                );
            }
            _ => {}
        }
    }

    fn focused(self, index: usize) -> bool {
        kit::focus::shows_focus(
            self.shell.policy(),
            self.focus.get() == Focus::Toolbar(index),
        )
    }

    fn header(self) -> View {
        let doc = self.document.get();
        let size = if self.shell.tv { 54. } else { 44. };
        let font = if self.shell.tv { 19. } else { 15. };
        let tool = move |i: usize, title: &'static str, button: &'static str| {
            view()
                .test_id(button)
                .h(px(size))
                .min_w(px(size))
                .items_center()
                .justify_center()
                .px(px(6.))
                .role(AccessibilityRole::Button)
                .label(title)
                .border_2()
                .border_color(move || {
                    if self.focused(i) {
                        ACCENT.rgba()
                    } else {
                        transparent()
                    }
                })
                .rounded(px(6.))
                .hover(|s| s.bg(RAISED))
                .on_press(move || {
                    self.shell.keys.set(false);
                    self.activate(i)
                })
                .child(label(title, font, PRIMARY))
        };
        view()
            .bg(BAR)
            .flex_none()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(3.))
                    .px(px(6.))
                    .py(px(4.))
                    .child(crate::kit::controls::sized_icon_button(
                        self.shell.ui_ctx,
                        BACK,
                        "返回",
                        size,
                        move || self.focused(0),
                        || false,
                        move || self.nav.pop(),
                    ))
                    .child(
                        label(
                            move || {
                                let feedback = self.feedback.get();
                                if feedback.is_empty() {
                                    self.document.get().source.label().to_owned()
                                } else {
                                    feedback
                                }
                            },
                            font,
                            MUTED,
                        )
                        .flex_1(),
                    )
                    .child(tool(1, "字号", "article-scale"))
                    .child(
                        (!doc.body.headings.is_empty())
                            .then(|| tool(2, "目录", "article-contents")),
                    )
                    .child((self.shell.tv && doc.topic.is_some()).then(|| {
                        crate::kit::controls::sized_icon_button(
                            self.shell.ui_ctx,
                            CHAT,
                            "评论",
                            size,
                            move || {
                                self.focused(
                                    2 + usize::from(!self.document.get().body.headings.is_empty()),
                                )
                            },
                            move || self.comments.get(),
                            move || {
                                self.shell.keys.set(false);
                                self.toggle_comments()
                            },
                        )
                        .test_id("article-comments")
                    })),
            )
            .child(
                view().h(px(2.)).bg(DIVIDER).child(
                    view()
                        .h_full()
                        .bg(ACCENT)
                        .w(move || relative(f32::from(self.progress.get()) / 100.)),
                ),
            )
    }

    fn render(self) -> View {
        let ctx = self.shell.ui_ctx;
        let wide = move || self.wide();
        let body_fraction = if self.shell.tv {
            0.62
        } else if matches!(self.document.get().source.kind, service::Kind::Post(_)) {
            0.58
        } else {
            0.61
        };
        let hidden = move || self.links.visible() || self.menu.get().is_some();
        view()
            .absolute()
            .inset_0()
            .bg(tokens::BG)
            .child(
                view()
                    .size_full()
                    .pt(move || px(ctx.get().overscan_padding().top))
                    .pb(move || px(ctx.get().overscan_padding().bottom))
                    .pl(move || px(ctx.get().overscan_padding().left))
                    .pr(move || px(ctx.get().overscan_padding().right))
                    .accessibility_elements_hidden(hidden)
                    .child(self.header())
                    .child(reader::discussion(
                        self.shell.tv,
                        body_fraction,
                        wide,
                        self.comments,
                        move || self.body(),
                        move || {
                            if self.shell.tv {
                                self.comments_view(wide)
                            } else {
                                view()
                                    .flex_1()
                                    .min_h_0()
                                    .child(dynamic(move || self.conversation(!wide())))
                            }
                        },
                    )),
            )
            .child(when(
                move || self.menu.get().is_some(),
                move || {
                    self.picker
                        .view(move || self.menu.set(None), move |i| self.choose(i))
                },
            ))
            .child(self.links.layer())
    }

    fn sort_bar(self) -> View {
        self.discussion.toolbar(
            || None,
            move |tool| {
                if self.discussion.activate(tool, self.panel) && !untracked(|| self.wide()) {
                    self.panel.scroll_to_index(
                        self.comment_start() as u32,
                        Percentage(0.),
                        px(0.),
                        false,
                    );
                }
            },
        )
    }

    fn conversation(self, combined: bool) -> View {
        let login = move || self.feedback.set("登录主账号后可评论".into());
        let start = if combined {
            self.comment_start() + 1
        } else {
            0
        };
        view()
            .flex_1()
            .min_h_0()
            .child(when(
                move || !combined && !self.discussion.in_replies(),
                move || self.sort_bar(),
            ))
            .child(self.discussion.with_content(
                self.panel,
                move |i| self.focus.get() == Focus::Discussion(i),
                move |i| {
                    self.focus.set(Focus::Discussion(i));
                    self.discussion.open(i)
                },
                login,
                (start, move |i| {
                    if i == start - 1 {
                        view()
                            .border_t_1()
                            .border_color(DIVIDER)
                            .child(self.sort_bar())
                    } else {
                        view().px(px(18.)).py(px(7.)).child(self.row(i))
                    }
                }),
                move |list| if combined { self.track(list) } else { list },
            ))
            .child(self.discussion.phone_replies(self.panel, login))
    }

    fn row(self, index: usize) -> View {
        if index == 0 {
            self.title()
        } else if index == self.comment_start() - 1 {
            self.interactions()
        } else {
            self.block(self.document.get().body.blocks.get(index - 1))
        }
    }

    fn comments_view(self, wide: impl Fn() -> bool + 'static) -> View {
        view()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(move || relative(if wide() { 0.38 } else { 1. }))
            .bg(BG)
            .border_l_1()
            .border_color(DIVIDER)
            .child(
                view()
                    .flex_1()
                    .accessibility_elements_hidden(move || self.discussion.reading())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(10.))
                            .child(
                                view()
                                    .role(AccessibilityRole::Button)
                                    .label("切换评论排序")
                                    .h(px(48.))
                                    .justify_center()
                                    .on_press(move || {
                                        self.focus.set(Focus::Discussion(0));
                                        self.discussion.toggle_sort(self.panel);
                                    })
                                    .child(label(
                                        move || {
                                            if self.discussion.sort.get() == Sort::Hot {
                                                "热门评论  ⇅"
                                            } else {
                                                "最新评论  ⇅"
                                            }
                                        },
                                        if self.shell.tv { 18. } else { 16. },
                                        ACCENT,
                                    )),
                            )
                            .child(crate::kit::controls::sized_icon_button(
                                self.shell.ui_ctx,
                                CLOSE,
                                "收起评论",
                                44.,
                                || false,
                                || false,
                                move || self.toggle_comments(),
                            )),
                    )
                    .child(self.discussion.view(
                        self.panel,
                        |list| list.element_ref(&self.panel),
                        move |i| self.focus.get() == Focus::Discussion(i),
                        move |i| {
                            self.focus.set(Focus::Discussion(i));
                            self.discussion.open(i)
                        },
                    )),
            )
            .child(self.discussion.replies(self.panel))
    }

    fn body(self) -> impl IntoElement {
        let count = self.comment_start() - usize::from(self.shell.tv);
        self.track(
            list(count, move |at| {
                view().w_full().child(dynamic(move || {
                    let index = at.index();
                    untracked(|| self.row(index))
                }))
            })
            .estimated_item_size(px(136.))
            .content_padding(px(18.))
            .row_gap(px(14.))
            .flex_1()
            .w_full()
            .max_w(px(if self.shell.tv { 920. } else { 760. }))
            .element_ref(&self.list),
        )
    }

    fn track(self, list: List) -> List {
        list.test_id("article-body")
            .initial_scroll_index(self.top.get().min(self.comment_start() - 1))
            .on_viewable_items_change(move |v: &ViewableItems| {
                if self.discussion.in_replies() {
                    return;
                }
                self.visible_media.set(v.viewable.and_then(|(first, last)| {
                    self.top.replace(first.min(self.comment_start() - 1));
                    let doc = self.document.get();
                    visible_media(&doc.body.blocks, first, last)
                }));
            })
            .on_scroll_drag_start(move |_: &Point<Points>| self.shell.keys.set(false))
            .event_throttle(65.)
            .on_scroll(move |e: &ScrollEvent| {
                self.scroll.replace(*e);
                let extent = (e.content_size.height.0 - e.size.height.0).max(1.);
                self.progress
                    .set((100. * e.offset.y.0 / extent).clamp(0., 100.) as u8);
            })
    }

    fn load_follow(self) {
        let Some(uid) = self.document.get().author.as_ref().map(|a| a.id) else {
            return;
        };
        self.following.set(Relation::Loading);
        self.shell.load(
            self.follow_read,
            Priority::Interactive,
            move |app| engagement::follow_status(app, uid),
            move |result| {
                self.following.set(match result {
                    Ok(status) if status.actor == uid || status.blocked => Relation::Hidden,
                    Ok(status) => Relation::Ready(status),
                    Err(error) if error.needs_sign_in() => Relation::Guest,
                    Err(_) => Relation::Failed,
                });
            },
        );
    }

    fn change_follow(self, status: engagement::Follow) {
        let client = self.shell.client.get();
        let epoch = self.shell.identity_epoch.get_untracked();
        self.following.set(Relation::Loading);
        self.feedback.set(String::new());
        Owner::detached().run(|| {
            spawn(async move {
                let result = client
                    .write(move |app| {
                        engagement::set_follow(app, status.actor, status.owner, !status.following)
                    })
                    .await;
                if self.following.try_get().is_none()
                    || self.shell.identity_epoch.try_get() != Some(epoch)
                {
                    return;
                }
                match result {
                    Ok(updated) => self.following.set(Relation::Ready(updated)),
                    Err(e) => {
                        self.following.set(Relation::Failed);
                        self.feedback.set(describe(&e));
                    }
                }
            })
        });
    }

    fn author_button(self) -> impl IntoElement {
        use crate::kit::controls::{ButtonVariant, button};
        when(
            move || self.following.get() != Relation::Hidden,
            move || {
                button(
                    self.shell.ui_ctx,
                    None,
                    move || match self.following.get() {
                        Relation::Failed => "重查关注状态",
                        Relation::Loading => "处理中…",
                        Relation::Ready(s) if s.following => "已关注",
                        _ => "＋ 关注",
                    },
                    ButtonVariant::Ghost,
                    || false,
                    move || !matches!(self.following.get(),Relation::Ready(s) if s.following),
                    move || self.following.get() != Relation::Loading,
                    move || {
                        self.shell.note_touch_input();
                        match self.following.get_untracked() {
                            Relation::Ready(s) if s.following => self.open_menu(Menu::Unfollow),
                            Relation::Ready(s) => self.change_follow(s),
                            Relation::Guest => self.feedback.set("登录主账号后可关注".into()),
                            Relation::Failed => self.load_follow(),
                            _ => {}
                        }
                    },
                )
                .test_id("article-follow")
            },
        )
    }

    fn update(self, action: app_core::article::ArticleUpdate) {
        if self.working.get_untracked() {
            return;
        }
        self.feedback.set(String::new());
        self.working.set(true);
        let doc = self.document.get();
        let client = self.shell.client.get();
        let epoch = self.shell.identity_epoch.get_untracked();
        Owner::detached().run(|| {
            spawn(async move {
                let result = client.write(move |app| doc.update(app, action)).await;
                if self.working.try_get().is_some()
                    && self.shell.identity_epoch.try_get() == Some(epoch)
                {
                    self.working.set(false);
                    if let Err(error) = result {
                        self.feedback.set(describe(&error));
                    }
                }
            })
        });
    }

    fn copy_link(self) {
        let copy = set_clipboard_text(self.document.get().source.url().to_string());
        spawn(async move {
            let message = match copy.await {
                ClipboardWrite::Written => "已复制链接",
                ClipboardWrite::Requested => "已请求复制链接",
                ClipboardWrite::Failed => "无法复制链接",
            };
            self.feedback.set(message.into());
        });
    }
    fn interactions(self) -> View {
        use app_core::article::ArticleUpdate;
        use reader::Action;
        #[derive(Clone, Copy)]
        enum Command {
            Update(ArticleUpdate),
            Copy,
            Comments,
        }
        view().w_full().child(dynamic(move || {
            let doc = self.document.get();
            let ready = !self.working.get();
            let mut items = doc
                .interaction_state()
                .actions()
                .map(|(update, stat)| {
                    let kind = match update {
                        ArticleUpdate::Like(..) => Action::Like,
                        ArticleUpdate::Favorite(..) => Action::Favorite,
                    };
                    kind.tool(stat.count.map(number), stat.active, Command::Update(update))
                        .enabled(ready)
                })
                .collect::<Vec<_>>();
            if self.shell.clipboard {
                items.push(Action::Share.tool(None, false, Command::Copy));
            }
            if doc.topic.is_some() {
                items.push(Action::Comments.tool(
                    doc.comments.map(number),
                    false,
                    Command::Comments,
                ));
            }
            reader::actions(&items, move |command| match command {
                Command::Copy => self.copy_link(),
                Command::Update(update) => self.update(update),
                Command::Comments => self.toggle_comments(),
            })
        }))
    }

    fn title(self) -> View {
        let doc = self.document.get();
        let tv = self.shell.tv;
        let mut info = vec![];
        if let Some(date) = &doc.published {
            info.push(date.to_owned());
        }
        let interactive = !tv;
        let interactions = doc.interaction_state();
        if (!interactive
            || !interactions
                .actions()
                .any(|(a, _)| matches!(a, app_core::article::ArticleUpdate::Like(..))))
            && let Some(likes) = interactions.like_count()
        {
            info.push(format!("{} 赞", number(likes)));
        }
        if let Some(comments) = doc.comments {
            info.push(format!("{} 评论", number(comments)));
        }
        let uid = doc.author.as_ref().map(|a| a.id);
        reader::Header {
            title: doc.title.clone(),
            cover: None,
            author: doc
                .author
                .as_ref()
                .map(|a| (a.name.clone(), a.avatar.clone())),
            meta: info.join("  ·  "),
        }
        .render(
            tv,
            1.,
            move || {
                if let Some(uid) = uid {
                    self.follow(Target::Creator(uid.into()));
                }
            },
            interactive.then(|| self.author_button()),
        )
    }

    fn block(self, block: Option<&Block>) -> View {
        let doc = self.document.get();
        match block {
            Some(Block::Repost(items)) => view()
                .w_full()
                .bg(tokens::SURFACE)
                .border_1()
                .border_color(DIVIDER)
                .rounded(px(10.))
                .p(px(12.))
                .gap(px(10.))
                .children(items.iter().map(|b| self.block(Some(b)))),
            Some(Block::Tag(label)) => view().flex_row().child(
                view()
                    .bg(RAISED)
                    .rounded_full()
                    .px(px(9.))
                    .py(px(3.))
                    .child(text(label.clone()).text_size(px(12.)).text_color(MUTED)),
            ),
            Some(Block::Paragraph(kind, runs)) => self.paragraph(*kind, runs),
            Some(Block::Media { reference, cover }) => {
                let idx = *reference;
                let label = &doc.body.references[idx].label;
                let tv = self.shell.tv;
                let selected = move || {
                    self.shell.keys.get()
                        && self.focus.get() == Focus::Body
                        && self.visible_media.get() == Some(Inline::Link(idx))
                };
                reader::media(idx, label.clone(), cover.clone(), tv, selected, move || {
                    self.link(idx)
                })
            }
            Some(Block::Rule) => reader::rule(),
            Some(Block::Album(range)) => {
                let start = range.start;
                view().items_center().child(rich::post_grid(
                    &format!("article-{start}"),
                    &doc.body.images[range.clone()],
                    range.len(),
                    move |i| self.show_picture(start + i),
                ))
            }
            Some(&Block::Image(i)) => {
                let picture = &doc.body.images[i];
                reader::picture(
                    i,
                    picture.url.clone(),
                    picture.size,
                    move || {
                        self.shell.keys.get()
                            && self.focus.get() == Focus::Body
                            && self.visible_media.get() == Some(Inline::Picture(i))
                    },
                    move || {
                        self.shell.keys.set(false);
                        self.show_picture(i);
                    },
                )
            }
            None => view(),
        }
    }
    fn paragraph(self, kind: TextKind, runs: &[Run]) -> View {
        let kind = match kind {
            TextKind::Heading => reader::Kind::Heading,
            TextKind::Quote => reader::Kind::Quote,
            TextKind::Code => reader::Kind::Code,
            TextKind::Paragraph => reader::Kind::Paragraph,
        };
        let spans = runs
            .iter()
            .map(|r| {
                let s = &r.span;
                let run = if let Some(source) = &s.emoji {
                    RichRun::Emote {
                        source: source.clone(),
                        label: s.text.clone(),
                        large: false,
                    }
                } else if let Some(i) = r.reference {
                    RichRun::link(s.text.clone(), i)
                } else {
                    RichRun::Plain(s.text.clone())
                };
                reader::Span {
                    run,
                    bold: s.bold,
                    italic: s.italic,
                    strike: s.strike,
                }
            })
            .collect();
        reader::paragraph(
            kind,
            spans,
            move || (if self.shell.tv { 21. } else { 15.5 }) * ZOOM[self.scale.get()],
            move |i| self.link(i),
        )
    }
}

#[cfg(test)]
mod tests;
