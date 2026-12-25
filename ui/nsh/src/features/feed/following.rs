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
    mine: Task,
}

impl Following {
    pub(super) fn new() -> Self {
        Self {
            authors: signal(None),
            request: Task::new(),
            pending: stored(false),
            mine: Task::new(),
        }
    }

    pub(super) fn clear(self) {
        self.mine.cancel();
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

    pub(super) fn last(self, family: crate::policy::UiFamily) -> Option<usize> {
        self.authors.with(|a| {
            a.as_ref().and_then(|a| {
                if family == crate::policy::UiFamily::LargeScreen {
                    Some(a.len() + 2)
                } else {
                    (!a.is_empty()).then_some(a.len() + 1)
                }
            })
        })
    }

    pub(super) fn open(self, b: Browser, index: usize) {
        let Some(authors) = self.authors.get_untracked() else {
            return;
        };
        if b.shell.family == crate::policy::UiFamily::LargeScreen {
            match index {
                0 => b.go(super::social::start(true, social::Filter::All)),
                i if i == authors.len() + 1 => b.go(Browse::Social(Stream::Authors.into())),
                i if i == authors.len() + 2 => self.own_posts(b),
                i => {
                    if let Some(author) = authors.get(i - 1) {
                        b.go(Browse::Social(
                            Link::Following(author.id).query(author.name.clone()),
                        ));
                    }
                }
            }
            return;
        }
        if index == 0 {
            if b.route.with_untracked(super::social::phone_index).is_none() {
                b.back();
            } else {
                b.go(super::social::start(true, social::Filter::All));
            }
            return;
        }
        let index = index - 1;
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
                            .children((0..=authors.len() + 1).map(move |index| {
                                let person = index.checked_sub(1).and_then(|i| authors.get(i));
                                let active = if index == 0 {
                                    selected.is_none()
                                } else {
                                    person.is_some_and(|a| Some(a.id) == selected)
                                };
                                let live = person.is_some_and(|a| a.room.is_some());
                                let update = person.is_some_and(|a| a.has_update);
                                let name = person.map_or_else(
                                    || {
                                        if index == 0 {
                                            "全部".to_owned()
                                        } else {
                                            "全部关注".to_owned()
                                        }
                                    },
                                    |a| a.name.clone(),
                                );
                                let focused = move || b.focused(Focus::Author(index));
                                let face = view()
                                    .size(px(46.))
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .border(px(2.))
                                    .border_color(if live {
                                        tokens::ACCENT.rgba()
                                    } else if active {
                                        tokens::INK.rgba().opacity(0.38)
                                    } else {
                                        tokens::transparent()
                                    })
                                    .child(if let Some(author) = person {
                                        rich::avatar(author.avatar.as_deref(), 38.).into_element()
                                    } else {
                                        icon(LIST, 23., || tokens::MUTED.rgba()).into_element()
                                    })
                                    .children(live.then(|| {
                                        view()
                                            .absolute()
                                            .bottom(px(-3.))
                                            .bg(tokens::ACCENT)
                                            .rounded(px(tokens::radius::SM))
                                            .px(px(4.))
                                            .child(label("直播中", 10., 0xffffff))
                                    }))
                                    .children((!live && update).then(|| {
                                        view()
                                            .absolute()
                                            .right(px(0.))
                                            .top(px(0.))
                                            .size(px(7.))
                                            .rounded_full()
                                            .bg(rgb(0xe65360))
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
                                            .text_color(if active {
                                                tokens::INK
                                            } else {
                                                tokens::MUTED
                                            })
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
                .text_color(tokens::INK),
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

impl Following {
    fn own_posts(self, b: Browser) {
        use app_core::accounts::{Identity, Purpose};
        use mobile_client::creator::{Location, Shelf};
        let epoch = b.shell.identity_epoch.get_untracked();
        let route = b.route.get_untracked();
        b.shell.load(
            self.mine,
            Priority::Interactive,
            |app| {
                mobile_client::account::snapshot(app)
                    .map(|snapshot| snapshot.selected[Purpose::Main.index()].1)
                    .map_err(|_| RequestError::Retryable("无法读取主账号".into()))
            },
            move |result| {
                if epoch != b.shell.identity_epoch.get_untracked()
                    || b.route.get_untracked() != route
                    || b.covered()
                {
                    return;
                }
                match result {
                    Ok(Identity::Saved(uid)) => b.open(Target::Creator(Location {
                        uid,
                        shelf: Shelf::Posts,
                    })),
                    Ok(Identity::Guest) => b.sheet.set(Some(Sheet::Account)),
                    Err(e) => b.notify(describe(&e)),
                }
            },
        );
    }

    pub(super) fn large_strip(self, b: Browser) -> impl IntoElement {
        let ctx = b.shell.ui_ctx;
        dynamic(move || {
            let authors = self.authors.get()?;
            if b.locked.get() {
                return None;
            }
            let selected = b.route.with(|r| match r {
                Browse::Social(Query {
                    stream: Stream::Following(uid),
                    ..
                }) => Some(*uid),
                _ => None,
            });
            let scale = TypeScale::for_distance(ctx.get().distance);
            let chip =
                move |i: usize, name: String, person: Option<&FollowedAuthor>, active: bool| {
                    let focused = move || b.focused(Focus::Author(i));
                    let base = view()
                        .test_id(&format!("following-{i}"))
                        .h(px(if ctx.get_untracked().is_tv() {
                            40.
                        } else {
                            36.
                        }))
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .px(px(10.))
                        .element_ref(&reveal_focused(ctx, focused))
                        .role(AccessibilityRole::Button)
                        .label(name.clone())
                        .accessibility_state(move || selection(active || focused()))
                        .on_press(move || {
                            b.shell.note_touch_input();
                            self.open(b, i);
                        })
                        .child(person.map(|person| {
                            view()
                                .child(rich::avatar(person.avatar.as_deref(), scale.body * 1.55))
                                .child(person.has_update.then(|| {
                                    view()
                                        .absolute()
                                        .top_0()
                                        .right_0()
                                        .size(px(7.))
                                        .rounded_full()
                                        .bg(rgb(0xe65360))
                                }))
                        }))
                        .child(
                            text(name)
                                .max_w(px(132.))
                                .number_of_lines(1)
                                .text_color(tokens::INK)
                                .text_size(px(scale.label)),
                        );
                    focus_chrome(
                        base.when(active, |v| v.bg(tokens::RAISED)),
                        ctx,
                        focused,
                        || false,
                        tokens::radius::SM,
                    )
                };
            Some(
                view()
                    .test_id("following-strip")
                    .px(px(12.))
                    .h(px(52.))
                    .flex_row()
                    .items_center()
                    .gap(px(4.))
                    .child(chip(0, "全部动态".into(), None, selected.is_none()))
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .mr(px(10.))
                            .child(
                                scroll()
                                    .horizontal()
                                    .w_full()
                                    .min_w_0()
                                    .scrollbar(false)
                                    .child(view().flex_row().gap(px(6.)).children(
                                        authors.iter().enumerate().map(|(i, author)| {
                                            chip(
                                                i + 1,
                                                author.name.clone(),
                                                Some(author),
                                                selected == Some(author.id),
                                            )
                                        }),
                                    )),
                            )
                            .child(
                                view()
                                    .absolute()
                                    .right_0()
                                    .top_0()
                                    .bottom_0()
                                    .w(px(32.))
                                    .pointer_events(PointerEvents::None)
                                    .bg_linear_to_r()
                                    .gradient_from(move || tokens::BG.rgba().opacity(0.))
                                    .gradient_to(move || tokens::BG.rgba()),
                            ),
                    )
                    .child(chip(authors.len() + 1, "更多".into(), None, false))
                    .child(view().w(px(1.)).h(px(16.)).bg(tokens::hairline))
                    .child(chip(authors.len() + 2, "我的动态".into(), None, false)),
            )
        })
    }
}
