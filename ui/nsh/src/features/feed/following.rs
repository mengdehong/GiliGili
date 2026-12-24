use super::*;
use crate::kit::{
    controls::pill_button,
    focus::{focus_chrome, reveal_focused},
};
use mobile_client::social::{self, FollowedAuthor, Link, Query, Stream};

#[derive(Clone, Copy)]
pub(super) struct Following {
    authors: Signal<Option<Rc<Vec<FollowedAuthor>>>>,
    request: Task,
    pending: Stored<bool>,
}

impl Following {
    pub(super) fn new() -> Self {
        Self {
            authors: signal(None),
            request: Task::new(),
            pending: stored(false),
        }
    }

    pub(super) fn clear(self) {
        self.request.cancel();
        self.pending.replace(false);
        self.authors.set(None);
    }

    pub(super) fn load(self, shell: Shell, refresh: bool) {
        if !refresh && (self.authors.get_untracked().is_some() || self.pending.get()) {
            return;
        }
        self.pending.replace(true);
        let epoch = shell.identity_epoch.get_untracked();
        shell.load(
            self.request,
            Priority::Background,
            social::following_strip,
            move |result| {
                self.pending.replace(false);
                if epoch != shell.identity_epoch.get_untracked() {
                    return;
                }
                match result {
                    Ok(authors) => self.authors.set(Some(Rc::new(authors))),
                    Err(e) if e.needs_sign_in() => self.authors.set(None),
                    Err(e) => log::warn!("followed authors: {}", e.diagnostic()),
                }
            },
        );
    }

    pub(super) fn empty(self) -> bool {
        self.authors
            .with(|a| a.as_ref().is_some_and(|a| a.is_empty()))
    }

    pub(super) fn last(self) -> Option<usize> {
        self.authors
            .with(|a| a.as_ref().filter(|a| !a.is_empty()).map(|a| a.len()))
    }

    pub(super) fn open(self, b: Browser, index: usize) {
        let Some(authors) = self.authors.get_untracked() else {
            return;
        };
        let route = if let Some(author) = authors.get(index) {
            if b.route.with_untracked(
                |r| matches!(r, Browse::Social(q) if q.stream==Stream::Following(author.id)),
            ) {
                b.back();
                return;
            }
            if let Some(room) = author.room {
                b.open(Target::Live(room));
                return;
            }
            Link::Following(author.id).query(author.name.clone())
        } else if index == authors.len() {
            Query::from(Stream::Authors)
        } else {
            return;
        };
        if b.route.with_untracked(super::social::phone_index).is_none() {
            b.reset_grid();
            b.route.set(Browse::Social(route));
            b.fetch(Load::Open);
        } else {
            b.open_grid(Browse::Social(route), None);
        }
    }

    pub(super) fn strip(self, b: Browser) -> impl IntoElement {
        let ctx = b.shell.ui_ctx;
        dynamic(move || {
            let authors = self.authors.get()?;
            if authors.is_empty() || b.locked.get() || !b.route.with(super::social::timeline) {
                return None;
            }
            let selected = b.route.with(|r| match r {
                Browse::Social(q) => match q.stream {
                    Stream::Following(id) => Some(id),
                    _ => None,
                },
                _ => None,
            });
            Some(
                scroll()
                    .horizontal()
                    .scrollbar(false)
                    .w_full()
                    .h(px(82.))
                    .test_id("following-strip")
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .px(px(tokens::space::SM))
                            .children((0..=authors.len()).map(move |index| {
                                let person = authors.get(index);
                                let active = person.is_some_and(|a| Some(a.id) == selected);
                                let live = person.is_some_and(|a| a.room.is_some());
                                let update = person.is_some_and(|a| a.has_update);
                                let name = person
                                    .map_or_else(|| "全部关注".to_owned(), |a| a.name.clone());
                                let focused = move || b.focused(Focus::Author(index));
                                let face = view()
                                    .size(px(46.))
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border(px(2.))
                                    .border_color(if live || active {
                                        rgb(tokens::ACCENT)
                                    } else {
                                        tokens::transparent()
                                    })
                                    .child(if let Some(author) = person {
                                        rich::avatar(author.avatar.as_deref(), 38.).into_element()
                                    } else {
                                        icon(LIST, 23., || rgb(tokens::MUTED)).into_element()
                                    })
                                    .children(live.then(|| {
                                        view()
                                            .absolute()
                                            .bottom(px(-3.))
                                            .bg(rgb(tokens::ACCENT))
                                            .rounded(px(tokens::radius::SM))
                                            .px(px(4.))
                                            .child(label("直播中", 10., 0xffffff))
                                    }))
                                    .children((!live && update).then(|| {
                                        view()
                                            .absolute()
                                            .right(px(0.))
                                            .top(px(0.))
                                            .size(px(9.))
                                            .rounded_full()
                                            .bg(rgb(tokens::ACCENT))
                                    }));
                                let base = view()
                                    .w(px(66.))
                                    .h(px(78.))
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.))
                                    .test_id(&format!("following-{index}"))
                                    .element_ref(&reveal_focused(ctx, focused))
                                    .role(AccessibilityRole::Button)
                                    .label(if live {
                                        format!("{name}，直播中")
                                    } else if update {
                                        format!("{name}，有新动态")
                                    } else {
                                        name.clone()
                                    })
                                    .accessibility_state(move || selection(active || focused()))
                                    .on_press(move || {
                                        b.shell.note_touch_input();
                                        self.open(b, index);
                                    })
                                    .child(face)
                                    .child(
                                        text(name)
                                            .text_size(px(12.))
                                            .text_color(rgb(if active {
                                                tokens::ACCENT
                                            } else {
                                                tokens::INK
                                            }))
                                            .number_of_lines(1)
                                            .max_w(px(62.)),
                                    );
                                focus_chrome(base, ctx, focused, || false, tokens::radius::SM)
                            })),
                    ),
            )
        })
    }
}

pub(super) fn guest(b: Browser) -> View {
    let ctx = b.shell.ui_ctx;
    view()
        .test_id("social-guest")
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(tokens::space::LG))
        .child(
            text("登录后查看关注动态")
                .text_size(px(17.))
                .text_color(rgb(tokens::INK)),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(tokens::space::MD))
                .child(
                    pill_button(
                        ctx,
                        None,
                        "登录",
                        move || b.focused(Focus::Card(0)),
                        || true,
                        move || {
                            b.shell.note_touch_input();
                            b.empty_action();
                        },
                    )
                    .test_id("social-login"),
                )
                .child(
                    pill_button(
                        ctx,
                        None,
                        "浏览话题",
                        move || b.focused(Focus::Topics),
                        || false,
                        move || {
                            b.shell.note_touch_input();
                            b.search_topics("");
                        },
                    )
                    .test_id("social-topics"),
                ),
        )
}
