//! Native document reader. Paragraphs and pictures are virtual rows. On wide
//! screens, discussion and the document have independent scroll positions.
use std::rc::Rc;

use app_core::{
    article::TextKind,
    dynamics::{DynamicAction, Reservation, plain_text},
};
use mobile_client::{
    article::{self as service, Block, Document, Run},
    catalog::engagement,
    social,
};
use ui_nsh_widgets::{article as reader, rich_text::Run as RichRun};

use super::*;
use crate::{
    features::feed::social::modals::{self, DynamicCallbacks, DynamicModal},
    picker::{Choice, Picker},
};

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
    Scale,
    Contents,
}

#[derive(Clone, Copy)]
enum Entry {
    Scale(usize),
    Author,
    Copy,
    ShareDm,
    Web,
    Post,
    Reactions,
    Repost,
    ExportImage,
    Edit,
    Pin(bool),
    Delete,
    Report,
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
            Block::Repost { blocks: items, .. } => {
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
    owner: Owner,
    shell: Shell,
    nav: Navigation,
    grid_link: GridLink,
    reload: Stored<Rc<dyn Fn()>>,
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
    modal: Signal<Option<DynamicModal>>,
    share_dm: Signal<bool>,
    pinned: Signal<bool>,
    reservation: Signal<Option<Reservation>>,
    reservation_busy: Signal<bool>,
    forwards: Signal<u64>,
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
    let returning = restored.is_some();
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
    shell.on_key(move |key| {
        if !active() {
            match key {
                "back" => nav.pop(),
                "ok" => match state.get_untracked() {
                    Some(Err((_, true))) => load(),
                    Some(Err((_, false))) => nav.pop(),
                    _ => {}
                },
                _ => {}
            }
        }
    });
    crate::kit::transition::navigate(shell.ui_ctx, returning)
        .test_id("article")
        .absolute()
        .inset_0()
        .bg(BG)
        .child(dynamic(move || match state.get() {
            Some(Ok(saved)) => {
                untracked(|| Reader::new(shell, nav, grid_link, Rc::new(load), saved).render())
            }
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
    fn new(
        shell: Shell,
        nav: Navigation,
        grid_link: GridLink,
        reload: Rc<dyn Fn()>,
        location: Location,
    ) -> Self {
        let meta = location.document.dynamic.clone();
        let document = stored(location.document);
        let links = rich::Links::new(shell, true, || {});
        let focus = signal(Focus::Body);
        let discussion = Discussion::new(shell, document.get().topic, links).with_article_sharing(
            document.get().source,
            move |index| {
                focus.set(Focus::Discussion(index));
            },
        );
        let this = Self {
            owner: Owner::current(),
            shell,
            nav,
            grid_link,
            reload: stored(reload),
            document,
            scale: signal(location.scale),
            list: element_ref(),
            scroll: stored(ScrollEvent::default()),
            top: stored(location.top),
            progress: signal(0),
            visible_media: signal(None),
            focus,
            picker: Picker::for_shell(shell),
            menu: signal(None),
            entries: stored(vec![]),
            working: signal(false),
            following: signal(Relation::Hidden),
            follow_read: Task::new(),
            feedback: signal(String::new()),
            links,
            comments: signal(false),
            discussion,
            panel: element_ref(),
            modal: signal_with(None, SignalEquals::Never),
            share_dm: signal(false),
            pinned: signal(meta.as_ref().is_some_and(|d| d.pinned)),
            reservation: signal_with(
                meta.as_ref().and_then(|d| d.reservation.clone()),
                SignalEquals::Never,
            ),
            reservation_busy: signal(false),
            forwards: signal(meta.as_ref().map_or(0, |d| d.forwards)),
        };
        if let Some(comments) = document.get().comments {
            this.discussion.total.set(Some(comments));
        }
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
        links.bind(move |action| match action {
            mobile_client::rich::Action::Open(target) => this.follow(target),
            mobile_client::rich::Action::Search(term) => {
                this.nav
                    .search_article(this.location(), term, this.grid_link);
            }
            mobile_client::rich::Action::Web(url) => {
                if !this.shell.tv {
                    this.shell
                        .open_web(crate::features::web::WebRequest::link(url));
                }
            }
            mobile_client::rich::Action::Jump(_) => {}
        });
        on_back_press(move || {
            this.key("back");
            true
        });
        shell.on_key(move |key| {
            this.shell.note_key_event(key);
            this.key(key);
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
                    if let Some(meta) = &doc.dynamic {
                        add(Entry::Reactions, "赞转名单".into(), "", false);
                        if self.shell.secure_storage {
                            add(Entry::Repost, "转发动态".into(), "", false);
                        }
                        add(Entry::ExportImage, "保存动态长图".into(), "", false);
                        if meta.owned && self.shell.secure_storage {
                            add(Entry::Edit, "编辑动态".into(), "", false);
                            let pinned = self.pinned.get_untracked();
                            add(
                                Entry::Pin(!pinned),
                                if pinned {
                                    "取消置顶"
                                } else {
                                    "置顶动态"
                                }
                                .into(),
                                "",
                                false,
                            );
                            add(Entry::Delete, "删除动态".into(), "", false);
                        } else if doc.author.is_some() && self.shell.secure_storage {
                            add(Entry::Report, "举报动态".into(), "", false);
                        }
                    }
                    if self.shell.secure_storage && doc.share_card.is_some() {
                        add(Entry::ShareDm, "通过私信分享".into(), "", false);
                    }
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
                    if self.shell.tv && matches!(reference.target, service::Link::Web(_)) {
                        continue;
                    }
                    let label = if reference.label.is_empty() {
                        format!("链接 {}", i + 1)
                    } else {
                        reference.label.clone()
                    };
                    let kind = match &reference.target {
                        service::Link::Target(_) => "站内链接",
                        service::Link::Search(_) => "搜索",
                        service::Link::Web(_) => "网页链接",
                    };
                    add(Entry::Link(i), label, kind, false);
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
            Entry::Section(row) => self.go_to(row),
            Entry::Post => self.follow(Target::Reading(self.document.get().source.as_post())),
            Entry::Reactions => self.open_reactions(),
            Entry::Repost => self.open_repost(),
            Entry::ExportImage => self.export_image(),
            Entry::Edit => self.open_edit(),
            Entry::Pin(pinned) => self.toggle_pin(pinned),
            Entry::Delete => {
                if let Some(meta) = &self.document.get().dynamic {
                    self.modal
                        .set(Some(DynamicModal::DeleteConfirm { id: meta.id }));
                }
            }
            Entry::Report => self.open_report(),
            Entry::Copy => self.copy_link(),
            Entry::ShareDm => self.share_dm.set(true),
            Entry::Web => {
                let url = self.document.get().source.url();
                self.shell.open_external_url(
                    url.to_string(),
                    Some(std::rc::Rc::new(move |msg| {
                        self.feedback.set(msg.to_owned())
                    })),
                );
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
                spawn_in(self.owner, async move {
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
            match &link.target {
                service::Link::Target(target) => self.follow(target.clone()),
                service::Link::Search(term) => {
                    self.nav
                        .search_article(self.location(), term.clone(), self.grid_link);
                }
                service::Link::Web(url) => {
                    if !self.shell.tv {
                        self.shell.open_web(
                            crate::features::web::WebRequest::link(url.clone())
                                .on_error(move |msg| self.feedback.set(msg.to_owned())),
                        );
                    }
                }
            }
        }
    }

    fn wide(self) -> bool {
        let ctx = self.shell.policy();
        ctx.detail_two_pane() && (ctx.is_tv() || ctx.viewport.width.0 > ctx.viewport.height.0)
    }

    fn comments_pane_width(self) -> f32 {
        let ctx = self.shell.policy();
        let usable = (ctx.viewport.width.0 - ctx.overscan_padding().horizontal()).max(1.);
        let min = 280.;
        let max = (usable * 0.44).clamp(min, 500.);
        let preferred = ctx
            .sidebars
            .detail
            .map(f32::from)
            .unwrap_or_else(|| (usable * 0.31).clamp(320., 400.));
        preferred.clamp(min, max)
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
        if self.share_dm.get_untracked() || self.modal.get_untracked().is_some() {
            return;
        }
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
                if self.discussion.has_failed_untracked() {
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
                    .child((!self.shell.tv && doc.dynamic.is_some()).then(|| {
                        crate::kit::controls::sized_icon_button(
                            self.shell.ui_ctx,
                            MORE_HORIZ,
                            "更多操作",
                            size,
                            || false,
                            || false,
                            move || {
                                self.shell.note_touch_input();
                                self.open_menu(Menu::Contents);
                            },
                        )
                        .test_id("article-more")
                    }))
                    .child((self.shell.tv && doc.topic.is_some()).then(|| {
                        crate::kit::controls::sized_icon_button(
                            self.shell.ui_ctx,
                            COMMENT,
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
            .child(view().h(px(1.)).bg(tokens::hairline).child(when(
                move || self.shell.tv || !self.wide() || !self.comments.get(),
                move || {
                    view()
                        .h(px(2.))
                        .bg(ACCENT)
                        .w(move || relative(f32::from(self.progress.get()) / 100.))
                },
            )))
    }

    fn render(self) -> View {
        let ctx = self.shell.ui_ctx;
        let wide = move || self.wide();
        let body_fraction = if self.shell.tv { 0.62 } else { 0.69 };
        let hidden = move || {
            self.links.visible()
                || self.menu.get().is_some()
                || self.modal.get().is_some()
                || self.discussion.has_modal()
                || self.share_dm.get()
        };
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
                        move || self.comments_pane_width(),
                        wide,
                        self.comments,
                        move || {
                            view()
                                .size_full()
                                .flex_col()
                                .items_center()
                                .child(when(
                                    move || !self.shell.tv && self.wide() && self.comments.get(),
                                    move || {
                                        view().w_full().h(px(2.)).bg(tokens::transparent()).child(
                                            view().h_full().bg(ACCENT).w(move || {
                                                relative(f32::from(self.progress.get()) / 100.)
                                            }),
                                        )
                                    },
                                ))
                                .child(self.body())
                        },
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
                        move || {
                            self.shell.policy_untracked().is_tablet().then(|| {
                                crate::sidebar::Sidebar::Detail
                                    .divider_at(self.shell, move || self.comments_pane_width())
                            })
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
            .child(dynamic(move || {
                let modal = self.modal.get()?;
                let cb = DynamicCallbacks {
                    on_close: Rc::new(move || self.modal.set(None)),
                    on_feedback: Rc::new(move |msg| self.feedback.set(msg)),
                    on_open_target: Rc::new(move |target| self.follow(target)),
                    on_published: Rc::new(move || {
                        self.forwards.update(|v| *v = v.saturating_add(1));
                    }),
                    on_edited: Rc::new(move |_| {
                        let reload = self.reload.get();
                        reload();
                    }),
                    on_deleted: Rc::new(move |_| self.nav.pop()),
                };
                Some(untracked(|| modals::render_modal(self.shell, modal, cb)))
            }))
            .child(dynamic(move || {
                if !self.share_dm.get() {
                    return None;
                }
                let card = self.document.get().share_card.clone()?;
                Some(untracked(move || {
                    crate::features::feed::notifications::share_modal(
                        self.shell,
                        card,
                        move || self.share_dm.set(false),
                        move |msg| self.feedback.set(msg.to_owned()),
                    )
                }))
            }))
            .child(self.links.layer())
    }

    fn sort_bar(self, split_header: bool) -> View {
        let on_tool = move |tool| {
            if self.discussion.activate(tool, self.panel) && !untracked(|| self.wide()) {
                self.panel.scroll_to_index(
                    self.comment_start() as u32,
                    Percentage(0.),
                    px(0.),
                    false,
                );
            }
        };
        if !split_header {
            return self.discussion.toolbar(|| None, on_tool);
        }
        view()
            .test_id("article-comments-header")
            .w_full()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(14.))
            .py(px(8.))
            .border_b_1()
            .border_color(tokens::hairline)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        text("评论")
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens::INK)
                            .number_of_lines(1),
                    )
                    .child(dynamic(move || {
                        let total = self.discussion.total.get()?;
                        Some(
                            text(number(total))
                                .text_size(px(12.))
                                .text_color(MUTED)
                                .number_of_lines(1),
                        )
                    })),
            )
            .child(self.discussion.toolbar_without_count(|| None, on_tool))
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
                move || self.sort_bar(true),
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
                            .child(self.sort_bar(false))
                    } else {
                        view().px(px(16.)).py(px(5.)).child(self.row(i))
                    }
                }),
                move |list| {
                    self.discussion.wrap_pull_refresh(if combined {
                        self.track(list)
                    } else {
                        list
                    })
                },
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
                                        18.,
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
        let pad_x = if self.shell.tv { 18. } else { 24. };
        self.track(
            list(count, move |at| {
                view().w_full().child(dynamic(move || {
                    let index = at.index();
                    untracked(|| self.row(index))
                }))
            })
            .estimated_item_size(px(136.))
            .content_padding_x(px(pad_x))
            .content_padding_y(px(14.))
            .row_gap(px(10.))
            .flex_1()
            .w_full()
            .max_w(px(if self.shell.tv { 920. } else { 720. }))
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
                        Relation::Failed => "重试",
                        Relation::Loading => "处理中",
                        Relation::Ready(s) if s.following => "已关注",
                        _ => "＋ 关注",
                    },
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    move || self.following.get() != Relation::Loading,
                    move || {
                        self.shell.note_touch_input();
                        match self.following.get_untracked() {
                            Relation::Ready(s) => self.change_follow(s),
                            Relation::Guest => self.feedback.set("登录主账号后可关注".into()),
                            Relation::Failed => self.load_follow(),
                            _ => {}
                        }
                    },
                )
                .w(move || {
                    px(ui_nsh_widgets::UserCard::follow_width(
                        self.shell.ui_ctx.get(),
                    ))
                })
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
                if self.working.try_set(false)
                    && self.shell.identity_epoch.try_get() == Some(epoch)
                    && let Err(error) = result
                {
                    self.feedback.set(describe(&error));
                }
            })
        });
    }

    fn copy_link(self) {
        let copy = crate::kit::status::copy_text(
            self.document.get().source.url().to_string(),
            "已复制链接",
        );
        spawn_in(self.owner, async move {
            self.feedback.set(copy.await.into());
        });
    }
    fn open_reactions(self) {
        if let Some(meta) = &self.document.get().dynamic {
            self.modal.set(Some(DynamicModal::Reactions {
                id: meta.id,
                initial: social::ReactionKind::Likes,
            }));
        }
    }

    fn open_repost(self) {
        if !self.shell.secure_storage {
            self.feedback.set("登录主账号后可转发动态".into());
            return;
        }
        let doc = self.document.get();
        if let Some(meta) = &doc.dynamic {
            let author = doc
                .author
                .as_ref()
                .map(|a| a.name.clone())
                .unwrap_or_default();
            let snippet = if !doc.title.is_empty() {
                doc.title.clone()
            } else {
                plain_text(&meta.post)
            };
            self.modal.set(Some(DynamicModal::Repost {
                id: meta.id,
                author,
                snippet,
            }));
        }
    }

    fn open_edit(self) {
        if !self.shell.secure_storage {
            self.feedback.set("登录主账号后可编辑动态".into());
            return;
        }
        if let Some(meta) = &self.document.get().dynamic {
            self.modal.set(Some(DynamicModal::Compose {
                edit: Some((meta.id, meta.post.clone())),
                initial_topic: None,
            }));
        }
    }

    fn open_report(self) {
        if !self.shell.secure_storage {
            self.feedback.set("登录主账号后可举报动态".into());
            return;
        }
        let doc = self.document.get();
        if let (Some(meta), Some(author)) = (&doc.dynamic, &doc.author) {
            self.modal.set(Some(DynamicModal::Report {
                id: meta.id,
                author: author.id,
                author_name: author.name.clone(),
            }));
        }
    }

    fn export_image(self) {
        if let Some(meta) = &self.document.get().dynamic {
            modals::export_long_image(self.shell, self.owner, meta.post.clone(), move |msg| {
                self.feedback.set(msg);
            });
        }
    }

    fn toggle_pin(self, pinned: bool) {
        if self.working.get_untracked() {
            return;
        }
        let Some(meta) = &self.document.get().dynamic else {
            return;
        };
        let id = meta.id;
        self.working.set(true);
        self.feedback.set(String::new());
        let client = self.shell.client.get();
        let epoch = self.shell.identity_epoch.get_untracked();
        spawn_in(self.owner, async move {
            let result = client
                .write(move |app| social::action(app, id, DynamicAction::Pin(pinned)))
                .await;
            self.working.set(false);
            if self.shell.identity_epoch.get_untracked() != epoch {
                return;
            }
            match result {
                Ok(()) => {
                    self.pinned.set(pinned);
                    self.feedback.set(
                        if pinned {
                            "已置顶动态"
                        } else {
                            "已取消置顶"
                        }
                        .into(),
                    );
                }
                Err(error) => self.feedback.set(modals::dynamic_error(&error)),
            }
        });
    }

    fn toggle_reservation(self, reservation: Reservation) {
        if !self.shell.secure_storage {
            self.feedback.set("登录主账号后可预约直播".into());
            return;
        }
        if self.reservation_busy.get_untracked() {
            return;
        }
        let Some(meta) = &self.document.get().dynamic else {
            return;
        };
        let id = meta.id;
        self.reservation_busy.set(true);
        self.feedback.set(String::new());
        let client = self.shell.client.get();
        let epoch = self.shell.identity_epoch.get_untracked();
        spawn_in(self.owner, async move {
            let result = client
                .write(move |app| social::toggle_reservation(app, id, &reservation))
                .await;
            self.reservation_busy.set(false);
            if self.shell.identity_epoch.get_untracked() != epoch {
                return;
            }
            match result {
                Ok(update) => {
                    self.reservation.update(|current| {
                        if let Some(res) = current.as_mut() {
                            social::apply_reservation_update(res, &update);
                        }
                    });
                    self.feedback.set("已更新直播预约状态".into());
                }
                Err(error) => self.feedback.set(modals::dynamic_error(&error)),
            }
        });
    }

    fn interactions(self) -> View {
        use app_core::article::ArticleUpdate;
        use reader::Action;
        use ui_nsh_widgets::dynamics::Tool;
        #[derive(Clone, Copy)]
        enum Command {
            Update(ArticleUpdate),
            Repost,
            Copy,
            Comments,
        }
        view()
            .w_full()
            .gap(px(10.))
            .child(dynamic(move || {
                let doc = self.document.get();
                let meta = doc.dynamic.as_ref()?;
                let vote = meta.vote.clone();
                let reservation = self.reservation.get();
                if vote.is_none() && reservation.is_none() {
                    return None;
                }
                let post_id = meta.id;
                let busy = move || self.reservation_busy.get();
                let desktop = self.shell.ui_ctx.get_untracked().is_tablet();
                Some(
                    view()
                        .w_full()
                        .gap(px(8.))
                        .child(vote.map(|(vote_id, title)| {
                            let open_title = title.clone();
                            modals::vote_card("detail", title.as_deref(), desktop, move || {
                                self.modal.set(Some(DynamicModal::Vote {
                                    post: post_id,
                                    vote: vote_id,
                                    title: open_title.clone(),
                                }));
                            })
                        }))
                        .child(reservation.map(|res| {
                            let toggle_res = res.clone();
                            modals::reservation_card(
                                "detail",
                                &res,
                                busy,
                                desktop,
                                move || self.toggle_reservation(toggle_res.clone()),
                                move |url| {
                                    if let Some(target) = app_core::links::LinkTarget::parse(&url)
                                        .and_then(Target::from_link)
                                    {
                                        self.follow(target);
                                    } else {
                                        self.shell.open_web(
                                            crate::features::web::WebRequest::link(url).on_error(
                                                move |msg| self.feedback.set(msg.to_owned()),
                                            ),
                                        );
                                    }
                                },
                            )
                        })),
                )
            }))
            .child(dynamic(move || {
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
                if doc.dynamic.is_some() && !self.shell.tv {
                    let forwards = self.forwards.get();
                    items.push(
                        Tool::new(number(forwards), Command::Repost)
                            .icon(REPOST, false)
                            .enabled(ready),
                    );
                }
                if doc.topic.is_some() {
                    items.push(Action::Comments.tool(
                        doc.comments.map(number),
                        false,
                        Command::Comments,
                    ));
                }
                if self.shell.tv && self.shell.clipboard {
                    items.push(Action::Share.tool(None, false, Command::Copy));
                }
                let more = (!self.shell.tv).then_some(move || self.open_menu(Menu::Contents));
                reader::actions(
                    &items,
                    move |command| match command {
                        Command::Copy => self.copy_link(),
                        Command::Update(update) => self.update(update),
                        Command::Repost => self.open_repost(),
                        Command::Comments => self.toggle_comments(),
                    },
                    more,
                )
            }))
    }

    fn title(self) -> View {
        let doc = self.document.get();
        let tv = self.shell.tv;
        let is_dynamic = doc.dynamic.is_some();
        let topic = doc.dynamic.as_ref().and_then(|d| d.topic.clone());
        let uid = doc.author.as_ref().map(|a| a.id);
        view()
            .w_full()
            .gap(px(8.))
            .child(dynamic(move || {
                let doc = self.document.get();
                let mut info = vec![];
                let mut badges = vec![];
                if self.pinned.get() {
                    if is_dynamic {
                        badges.push(("置顶".to_owned(), true));
                    } else {
                        info.push("置顶".to_owned());
                    }
                }
                if doc.dynamic.as_ref().is_some_and(|d| d.private) {
                    badges.push(("仅自己可见".to_owned(), false));
                }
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
                if (!is_dynamic || tv)
                    && let Some(comments) = doc.comments
                {
                    info.push(format!("{} 评论", number(comments)));
                }
                reader::Header {
                    title: doc.title.clone(),
                    author: doc
                        .author
                        .as_ref()
                        .map(|a| (a.name.clone(), a.avatar.clone())),
                    meta: info.join(" · "),
                    badges,
                    dynamic: is_dynamic,
                }
                .render(
                    tv,
                    move || {
                        if let Some(uid) = uid {
                            self.follow(Target::Creator(uid.into()));
                        }
                    },
                    interactive.then(|| self.author_button()),
                )
            }))
            .child(topic.map(|tag| {
                let topic_id = tag.id;
                let label = format!("#{}#", tag.name.trim_matches('#'));
                view().flex_row().child(
                    view()
                        .test_id("article-topic-chip")
                        .flex_row()
                        .items_center()
                        .gap(px(3.))
                        .px(px(8.))
                        .py(px(3.))
                        .rounded_full()
                        .bg(tokens::SELECTION)
                        .role(AccessibilityRole::Button)
                        .label(label.clone())
                        .on_press(move || {
                            self.follow(Target::Social(social::Link::Topic(topic_id)));
                        })
                        .child(text(label).text_size(px(12.)).text_color(tokens::ACCENT)),
                )
            }))
    }

    fn font_size(self) -> f32 {
        (if self.shell.tv { 21. } else { 15. }) * ZOOM[self.scale.get()]
    }

    fn block(self, block: Option<&Block>) -> View {
        self.block_in(block, false, 0)
    }

    fn block_in(self, block: Option<&Block>, quoted: bool, depth: usize) -> View {
        let doc = self.document.get();
        match block {
            Some(Block::Repost { meta, blocks }) => {
                let source = meta.source;
                let author_uid = meta.author.as_ref().map(|a| a.id);
                let topic_id = meta.topic.as_ref().map(|t| t.id);
                let header = reader::RepostHeader {
                    author: meta
                        .author
                        .as_ref()
                        .map(|a| (a.name.clone(), a.avatar.clone())),
                    published: meta.published.clone(),
                    title: meta.title.clone(),
                    topic: meta
                        .topic
                        .as_ref()
                        .filter(|t| !t.name.trim().is_empty())
                        .map(|t| t.name.trim_matches('#').to_owned()),
                };
                let body_end = blocks
                    .iter()
                    .take_while(|b| matches!(b, Block::Paragraph(TextKind::Paragraph, _)))
                    .count();
                let (chars, newlines) =
                    blocks[..body_end].iter().fold((0usize, 0usize), |acc, b| {
                        if let Block::Paragraph(_, runs) = b {
                            runs.iter().fold(acc, |(c, n), r| {
                                (
                                    c + r.span.text.chars().count(),
                                    n + r.span.text.matches('\n').count(),
                                )
                            })
                        } else {
                            acc
                        }
                    });
                let collapsible =
                    !self.shell.tv && body_end > 0 && (body_end > 1 || chars > 160 || newlines > 4);
                let mut children = Vec::new();
                if collapsible {
                    let expanded = signal(false);
                    let id = format!("{depth}");
                    let paragraphs: Rc<Vec<Vec<reader::Span<usize>>>> = Rc::new(
                        blocks[..body_end]
                            .iter()
                            .filter_map(|b| match b {
                                Block::Paragraph(_, runs) => Some(self.paragraph_spans(runs)),
                                _ => None,
                            })
                            .collect(),
                    );
                    let paragraphs_view = paragraphs.clone();
                    children.push(
                        view()
                            .w_full()
                            .gap(px(6.))
                            .child(dynamic(move || {
                                if expanded.get() {
                                    view().w_full().gap(px(6.)).children(
                                        paragraphs_view.iter().cloned().map(|spans| {
                                            reader::paragraph_with_lines(
                                                reader::Kind::Paragraph,
                                                spans,
                                                move || self.font_size(),
                                                None,
                                                move |i| self.link(i),
                                            )
                                        }),
                                    )
                                } else {
                                    let first =
                                        paragraphs_view.first().cloned().unwrap_or_default();
                                    reader::paragraph_with_lines(
                                        reader::Kind::Paragraph,
                                        first,
                                        move || self.font_size(),
                                        Some(5),
                                        move |i| self.link(i),
                                    )
                                }
                            }))
                            .child(reader::expand_toggle(&id, expanded, move || {
                                expanded.update(|v| *v = !*v);
                            })),
                    );
                    for item in &blocks[body_end..] {
                        children.push(self.block_in(Some(item), true, depth + 1));
                    }
                } else {
                    for item in blocks {
                        children.push(self.block_in(Some(item), true, depth + 1));
                    }
                }
                let id = format!("{depth}");
                reader::repost_card(
                    &id,
                    header,
                    self.shell.tv,
                    move || self.font_size(),
                    move || self.follow(Target::Reading(source)),
                    author_uid.map(|uid| move || self.follow(Target::Creator(uid.into()))),
                    topic_id
                        .map(|tid| move || self.follow(Target::Social(social::Link::Topic(tid)))),
                    children,
                )
            }
            Some(Block::Tag(label)) => view().flex_row().child(
                view()
                    .bg(RAISED)
                    .rounded(px(tokens::radius::SM))
                    .px(px(9.))
                    .py(px(3.))
                    .child(text(label.clone()).text_size(px(12.)).text_color(MUTED)),
            ),
            Some(Block::Paragraph(kind, runs)) => self.paragraph(*kind, runs),
            Some(Block::Media {
                reference,
                cover,
                badge,
                meta,
            }) => {
                let idx = *reference;
                let label = &doc.body.references[idx].label;
                let tv = self.shell.tv;
                let selected = move || {
                    self.shell.keys.get()
                        && self.focus.get() == Focus::Body
                        && self.visible_media.get() == Some(Inline::Link(idx))
                };
                reader::media(
                    idx,
                    label.clone(),
                    cover.clone(),
                    badge.clone(),
                    meta.clone(),
                    tv,
                    selected,
                    move || self.link(idx),
                )
            }
            Some(Block::Rule) => crate::kit::divider(),
            Some(Block::Album(range)) => {
                let start = range.start;
                let grid = rich::post_grid(
                    &format!("article-{start}"),
                    &doc.body.images[range.clone()],
                    range.len(),
                    move |i| self.show_picture(start + i),
                );
                if quoted {
                    view().w_full().child(grid)
                } else {
                    view().w_full().items_start().child(grid)
                }
            }
            Some(&Block::Image(i)) => {
                let picture = &doc.body.images[i];
                let display = mobile_client::rich::width_thumbnail(&picture.url, 960)
                    .unwrap_or_else(|| picture.url.clone());
                reader::picture(
                    i,
                    display,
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
    fn paragraph_spans(self, runs: &[Run]) -> Vec<reader::Span<usize>> {
        let doc = self.document.get();
        runs.iter()
            .map(|r| {
                let s = &r.span;
                let interactive_ref = r.reference.filter(|&idx| {
                    !(self.shell.tv
                        && matches!(
                            doc.body.references.get(idx).map(|r| &r.target),
                            Some(service::Link::Web(_))
                        ))
                });
                let run = if let Some(source) = &s.emoji {
                    RichRun::Emote {
                        source: source.clone(),
                        label: s.text.clone(),
                        large: s.emoji_size == app_core::comments::EmoteSize::Large,
                    }
                } else if let Some(i) = interactive_ref {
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
            .collect()
    }

    fn paragraph(self, kind: TextKind, runs: &[Run]) -> View {
        let kind = match kind {
            TextKind::Heading => reader::Kind::Heading,
            TextKind::Quote => reader::Kind::Quote,
            TextKind::Code => reader::Kind::Code,
            TextKind::Paragraph => reader::Kind::Paragraph,
        };
        reader::paragraph(
            kind,
            self.paragraph_spans(runs),
            move || self.font_size(),
            move |i| self.link(i),
        )
    }
}

#[cfg(test)]
mod tests;
