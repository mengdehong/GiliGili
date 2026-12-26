use super::*;
use crate::kit::controls::pill_button;
use mobile_client::social::{self, Link, Query, Stream};
use ui_nsh_widgets::relations::Author as FollowedAuthor;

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
                    Ok(authors) => self.authors.set(Some(Rc::new(
                        authors
                            .into_iter()
                            .map(|a| FollowedAuthor {
                                id: a.id,
                                name: a.name,
                                avatar: a.avatar,
                                room: a.room,
                                has_update: a.has_update,
                            })
                            .collect(),
                    ))),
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
            if authors.is_empty()
                || b.load.with(FeedLoad::needs_sign_in)
                || !b.route.with(super::social::timeline)
            {
                return None;
            }
            let selected = b.route.with(|r| match r {
                Browse::Social(q) => match q.stream {
                    Stream::Following(id) => Some(id),
                    _ => None,
                },
                _ => None,
            });
            Some(ui_nsh_widgets::relations::following_strip(
                ctx,
                false,
                authors.as_slice(),
                selected,
                move |i| b.focused(Focus::Author(i)),
                move |i| {
                    b.shell.note_touch_input();
                    self.open(b, i);
                },
            ))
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
            if b.load.with(FeedLoad::needs_sign_in) {
                return None;
            }
            let selected = b.route.with(|r| match r {
                Browse::Social(Query {
                    stream: Stream::Following(uid),
                    ..
                }) => Some(*uid),
                _ => None,
            });
            Some(ui_nsh_widgets::relations::following_strip(
                ctx,
                true,
                authors.as_slice(),
                selected,
                move |i| b.focused(Focus::Author(i)),
                move |i| {
                    b.shell.note_touch_input();
                    self.open(b, i);
                },
            ))
        })
    }
}
