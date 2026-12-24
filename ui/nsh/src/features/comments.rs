//! One paged conversation for videos and articles. The caller owns keyboard
//! focus in the page, and the reply panel owns focus within a thread.
use std::collections::HashSet;

mod large_screen;
mod phone;
mod replies;

use super::rich::Links;
use app_core::comments::{Comment, Sort};
use app_core::links::CommentAnchor;
use mobile_client::{replies::Topic, rich as prose};
use std::sync::Arc;

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Discussion {
    shell: Shell,
    topic: Option<Topic>,
    pub sort: Signal<Sort>,
    rows: Signal<Vec<Arc<Comment>>>,
    links: Links,
    pub anchor: Stored<Option<CommentAnchor>>,
    located: Signal<Option<bool>>,
    error: Stored<String>,
    next: Stored<Option<String>>,
    pending_append: Stored<bool>,
    request: Task,
    loading: Signal<bool>,
    pub failed: Signal<bool>,
    replying: Signal<Option<Arc<Comment>>>,
    thread: Stored<Option<replies::Panel>>,
    epoch: Stored<u64>,
    bound: Stored<Option<Topic>>,
    total: Signal<Option<u64>>,
    phone: phone::Controls,
}

impl Discussion {
    pub(super) fn new(shell: Shell, topic: Option<Topic>, links: Links) -> Self {
        let this = Self {
            shell,
            topic,
            links,
            anchor: stored(None),
            located: signal(None),
            error: stored(String::new()),
            sort: signal(Sort::Hot),
            rows: signal_with(Vec::new(), SignalEquals::Never),
            next: stored(None),
            pending_append: stored(false),
            request: Task::new(),
            loading: signal(false),
            failed: signal(false),
            replying: signal(None),
            thread: stored(None),
            epoch: stored(shell.identity_epoch.get_untracked()),
            bound: stored(None),
            total: signal(None),
            phone: phone::Controls::new(),
        };
        if topic.is_some_and(Topic::phone_interactions) {
            effect(move || {
                let epoch = shell.identity_epoch.get();
                if this.epoch.replace(epoch) != epoch {
                    let active = this.loading.get_untracked()
                        || this.failed.get_untracked()
                        || this.bound.get().is_some();
                    this.close_replies();
                    this.phone.clear();
                    this.bound.replace(None);
                    if active {
                        this.load(false);
                    }
                }
            });
        }
        this
    }

    pub(super) fn current_anchor(self) -> Option<CommentAnchor> {
        self.thread
            .get()
            .map(|thread| thread.anchor())
            .or_else(|| self.anchor.get())
    }

    pub(super) fn len(self) -> usize {
        self.rows.with_untracked(Vec::len)
    }

    pub(super) fn show(self) {
        if self.len() == 0 && !self.loading.get_untracked() {
            self.load(false);
        }
    }

    pub(super) fn retry(self) {
        let append = self.pending_append.get();
        self.failed.set(false);
        self.load(append);
    }

    pub(super) fn toggle_sort(self, panel: ElementRef) {
        self.sort.update(|sort| {
            *sort = match sort {
                Sort::Hot => Sort::New,
                Sort::New => Sort::Hot,
            }
        });
        panel.scroll_to_offset(px(0.), false);
        self.load(false);
    }

    fn load(self, append: bool) {
        if append
            && (self.loading.get_untracked()
                || self.failed.get_untracked()
                || self.next.get().is_none())
        {
            return;
        }
        let Some(topic) = self.topic else { return };
        if self.epoch.get() != self.shell.identity_epoch.get_untracked() {
            self.rows.set(vec![]);
            self.failed.set(true);
            return;
        }
        self.failed.set(false);
        self.loading.set(true);
        self.pending_append.replace(append);
        if !append {
            self.located.set(None);
            self.next.replace(None);
            self.rows.set(vec![]);
        }
        let reader = self.bound.get().and_then(Topic::expected);
        let epoch = self.epoch.get();
        let offset = self.next.get();
        let previous = offset.clone();
        let sort = self.sort.get_untracked();
        let anchor = self.anchor.get();
        self.shell.load(
            self.request,
            Priority::Interactive,
            move |app| {
                let bound = topic.bind(app, reader)?;
                bound
                    .anchored(app, sort, offset.as_deref(), anchor)
                    .map(|page| (page, bound))
            },
            move |result| {
                self.loading.set(false);
                if epoch != self.shell.identity_epoch.get_untracked() {
                    self.rows.set(vec![]);
                    self.failed.set(true);
                    return;
                }
                match result {
                    Ok(((page, located), bound)) => {
                        self.bound.replace(Some(bound));
                        if !append && page.total.is_some() {
                            self.total.set(page.total);
                        }
                        if located.is_some() {
                            self.located.set(located);
                        }
                        let before = self.len();
                        self.rows.update(|rows| {
                            let mut seen: HashSet<_> = rows.iter().map(|row| row.id).collect();
                            rows.extend(
                                page.items
                                    .into_iter()
                                    .filter(|row| seen.insert(row.id))
                                    .take(1000 - rows.len())
                                    .map(Arc::new),
                            );
                        });
                        let count = self.len();
                        self.next.replace(page.next.filter(|s| {
                            count < 1000
                                && count > before
                                && !s.is_empty()
                                && s.len() <= 8192
                                && Some(s) != previous.as_ref()
                        }));
                        log::info!("comments loaded items={count}");
                    }
                    Err(error) => {
                        log::warn!("comments: {}", error.diagnostic());
                        self.error.replace(describe(&error));
                        self.failed.set(true);
                    }
                }
            },
        );
    }

    pub(super) fn open(self, index: usize) {
        if let Some(comment) = self.rows.with_untracked(|rows| rows.get(index).cloned()) {
            self.phone.back(false);
            self.replying.set(Some(comment));
        }
    }

    pub(super) fn key(self, key: &str) -> bool {
        if key == "back" && self.phone.back(self.replying.get_untracked().is_some()) {
            return true;
        }
        if let Some(panel) = self.thread.get() {
            panel.key(step_key(key, false), move || self.close_replies());
            return true;
        }
        false
    }

    pub(super) fn close_replies(self) {
        if let Some(panel) = self.thread.replace(None) {
            panel.cancel();
        }
        self.phone.sheet.clear();
        self.replying.set(None);
    }

    pub(super) fn in_replies(self) -> bool {
        self.replying.with(Option::is_some)
    }

    pub(super) fn replies(self) -> impl IntoElement {
        self.layer(move |panel| panel.view(move || self.close_replies()))
    }

    fn layer(self, render: impl Fn(replies::Panel) -> View + Copy + 'static) -> impl IntoElement {
        dynamic(move || {
            let topic = self.bound.get().or(self.topic)?;
            self.replying.get().map(|root| {
                untracked(|| {
                    let target = self
                        .anchor
                        .get()
                        .filter(|a| a.root == Some(root.id) && a.id != root.id)
                        .map(|a| a.id);
                    let panel = replies::Panel::new(self.shell, topic, root, self.links, target);
                    self.thread.replace(Some(panel));
                    cleanup(move || {
                        self.thread.replace(None);
                    });
                    view()
                        .absolute()
                        .inset_0()
                        .test_id("comment-replies")
                        .child(render(panel))
                })
            })
        })
    }
}
