mod render;
#[cfg(test)]
mod tests;

use std::{
    num::{NonZeroU32, NonZeroU64},
    rc::Rc,
    sync::Arc,
};

use app_core::{
    comments::{Comment, Sort, Vote},
    links::CommentAnchor,
};
use nsh_client::{
    replies::{Batch, Change, Edit, Location, Thread, Topic},
    rich::{self, Prose},
};
use ui_model::comments::{DEFAULT_FOLD_DEPTH, ReplyRow, ThreadMode};

use super::Discussion;
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Time,
    Hot,
    Tree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Context,
    Branch,
    Like,
    Dislike,
    Reply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Close,
    Refresh,
    Order(Order),
    Previous,
    Retry,
    Next,
    End,
    Row(NonZeroU64),
    Action(NonZeroU64, Action),
}

impl Focus {
    fn id(self) -> Option<NonZeroU64> {
        match self {
            Self::Row(id) | Self::Action(id, _) => Some(id),
            _ => None,
        }
    }
}

const FILL_PAGES: u8 = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Reset,
    Page(NonZeroU32),
    Fill(NonZeroU32, u8),
}

impl Request {
    fn page(self) -> NonZeroU32 {
        match self {
            Self::Reset => NonZeroU32::MIN,
            Self::Page(page) | Self::Fill(page, _) => page,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum PanelPhase {
    Idle,
    Loading { request: Request, pull: bool },
    Failed { request: Request, message: String },
    Closed,
}

impl PanelPhase {
    fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    fn is_refreshing(&self) -> bool {
        matches!(self, Self::Loading { pull: true, .. })
    }

    fn is_non_fill_loading(&self) -> bool {
        match self {
            Self::Loading { request, .. } => !matches!(request, Request::Fill(..)),
            Self::Idle | Self::Failed { .. } | Self::Closed => false,
        }
    }

    fn is_closed(&self) -> bool {
        matches!(self, Self::Closed)
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::Failed { message, .. } => Some(message.as_str()),
            Self::Idle | Self::Loading { .. } | Self::Closed => None,
        }
    }

    fn retry_request(&self) -> Request {
        match self {
            Self::Loading { request, .. } | Self::Failed { request, .. } => *request,
            Self::Idle | Self::Closed => Request::Reset,
        }
    }
}

struct Full {
    row: Arc<Comment>,
    body: Prose,
    photos: Vec<rich::Picture>,
}

#[derive(Clone, Copy)]
pub(super) struct Panel {
    shell: Shell,
    discussion: Discussion,
    topic: Topic,
    pub(super) root_id: NonZeroU64,
    login: Stored<Option<Rc<dyn Fn()>>>,
    root: Signal<Comment>,
    thread: Stored<Option<Thread>>,
    rows: Signal<Vec<ReplyRow>>,
    order: Signal<Order>,
    context: Signal<Option<NonZeroU64>>,
    previous: Signal<Option<NonZeroU32>>,
    next: Signal<Option<NonZeroU32>>,
    focus: Signal<Focus>,
    phase: Signal<PanelPhase>,
    request: Task,
    pub(super) list: ElementRef,
    overlay: bool,
    start: Memo<usize>,
    loaded: Signal<usize>,
    expanded: Signal<Option<Arc<Full>>>,
    format: Task,
    only_text: bool,
    target: Option<NonZeroU64>,
    location: Signal<Location>,
    reader: ElementRef,
    scroll: Stored<ScrollEvent>,
    epoch: u64,
}

impl Panel {
    pub(super) fn new(
        discussion: Discussion,
        topic: Topic,
        list: ElementRef,
        parent: Arc<Comment>,
        target: Option<NonZeroU64>,
        login: Option<Rc<dyn Fn()>>,
    ) -> Self {
        let shell = discussion.shell;
        let only_text = target.is_none() && parent.root.is_none() && parent.reply_count == 0;
        let root_id = parent.root.unwrap_or(parent.id);
        let overlay = login.is_some() && !shell.tv && !only_text;
        let this = Self {
            shell,
            discussion,
            topic,
            root_id,
            login: stored(login),
            root: signal((*parent).clone()),
            thread: stored(None),
            rows: signal_with(Vec::new(), SignalEquals::Never),
            order: signal(Order::Time),
            context: signal(None),
            previous: signal(None),
            next: signal(None),
            focus: signal(Focus::Row(root_id)),
            phase: signal(PanelPhase::Idle),
            request: Task::new(),
            overlay,
            list: if overlay { element_ref() } else { list },
            start: computed(move || {
                if overlay {
                    return 0;
                }
                discussion
                    .rows
                    .with(|rows| rows.iter().position(|row| row.id == root_id).unwrap_or(0))
            }),
            loaded: signal(0),
            expanded: signal_with(None, SignalEquals::Never),
            format: Task::new(),
            only_text,
            target,
            location: signal(Location::Ordinary),
            reader: element_ref(),
            scroll: stored(ScrollEvent::default()),
            epoch: shell.identity_epoch.get_untracked(),
        };
        let supports_tree = shell.policy_untracked().is_tablet() || shell.tv;
        let _ = supports_tree;
        effect(move || {
            if !this.supports_tree() && this.order.get_untracked() == Order::Tree {
                this.stop_fill();
                this.order.set(Order::Time);
                this.thread.with(|thread| {
                    if let Some(thread) = thread {
                        thread.ordered(false);
                    }
                });
                this.rebuild();
            }
            if !this.shows_collapse() && this.focus.get_untracked() == Focus::End {
                this.focus.set(Focus::Row(this.root_id));
            }
        });
        effect(move || {
            if this.shell.identity_epoch.get() != this.epoch {
                this.request.cancel();
                let request = this.phase.with_untracked(PanelPhase::retry_request);
                if !this.phase.with_untracked(PanelPhase::is_closed) {
                    this.phase.set(PanelPhase::Failed {
                        request,
                        message: "评论账号已变更，请关闭后重新打开回复".into(),
                    });
                }
            } else if lifecycle() == Lifecycle::Background
                && let PanelPhase::Loading { request, .. } = this.phase.get_untracked()
            {
                this.request.cancel();
                this.phase.set(PanelPhase::Failed {
                    request,
                    message: "读取已暂停，可重试继续".into(),
                });
            }
        });
        if only_text || parent.root.is_some_and(|root| root != parent.id) {
            this.expand((*parent).clone());
        }
        this
    }

    pub(super) fn load(self) {
        if !self.only_text {
            self.fetch(self.phase.with_untracked(PanelPhase::retry_request));
            spawn(async move {
                next_frame().await;
                if !self.phase.with_untracked(PanelPhase::is_closed) {
                    self.reveal();
                }
            });
        }
    }

    pub(super) fn anchor(self) -> CommentAnchor {
        let id = self
            .expanded
            .with_untracked(|f| f.as_ref().map(|f| f.row.id))
            .or_else(|| self.focus.get_untracked().id())
            .unwrap_or(self.root_id);
        CommentAnchor {
            id,
            root: Some(self.root_id),
        }
    }

    pub(super) fn cancel(self) {
        self.format.cancel();
        self.phase.set(PanelPhase::Closed);
        self.request.cancel();
    }

    fn fetch(self, request: Request) {
        let _ = self.fetch_with(request, false);
    }

    fn is_refreshing(self) -> bool {
        self.phase.with(PanelPhase::is_refreshing)
    }

    fn is_refreshing_untracked(self) -> bool {
        self.phase.with_untracked(PanelPhase::is_refreshing)
    }

    fn pull_refresh(self) -> bool {
        if self.only_text || self.discussion.phone.busy.get_untracked() {
            return false;
        }
        if self.is_refreshing_untracked() {
            return true;
        }
        self.stop_fill();
        self.fetch_with(Request::Reset, true)
    }

    fn fetch_with(self, request: Request, pull: bool) -> bool {
        if self
            .phase
            .with_untracked(|p| p.is_loading() || p.is_closed())
            || lifecycle() == Lifecycle::Background
        {
            return false;
        }
        if self.shell.identity_epoch.get_untracked() != self.epoch {
            self.phase.set(PanelPhase::Failed {
                request,
                message: "评论账号已变更，请关闭后重新打开回复".into(),
            });
            return false;
        }
        let page = request.page();
        let looking = matches!(request, Request::Reset)
            || (self.location.get_untracked() == Location::More
                && self.next.get_untracked() == Some(page));
        let target = self.target.filter(|_| looking);
        let priority = if matches!(request, Request::Fill(..)) {
            Priority::Background
        } else {
            Priority::Interactive
        };
        self.phase.set(PanelPhase::Loading { request, pull });
        let display = self.discussion.display.get();
        self.shell.load(
            self.request,
            priority,
            move |app| display.replies(app, self.topic, self.root_id, page, target),
            move |result| {
                if self.phase.with_untracked(PanelPhase::is_closed)
                    || self.shell.identity_epoch.get_untracked() != self.epoch
                {
                    return;
                }
                self.phase.set(PanelPhase::Idle);
                match result {
                    Ok(batch) => {
                        if let Err((retry_request, error)) = self.receive(request, batch) {
                            self.failed(retry_request, error);
                        }
                    }
                    Err(error) => self.failed(request, error),
                }
            },
        );
        true
    }

    fn fill(self, pages: u8) {
        if pages == 0
            || self.order.get_untracked() == Order::Time
            || self.context.get_untracked().is_some()
            || self.phase.with_untracked(|p| p.error().is_some())
            || self.location.get_untracked() == Location::More
        {
            return;
        }
        if let Some(page) = self.previous.get_untracked().or(self.next.get_untracked()) {
            self.fetch(Request::Fill(page, pages - 1));
        }
    }

    fn stop_fill(self) {
        if matches!(
            self.phase.get_untracked(),
            PanelPhase::Loading {
                request: Request::Fill(..),
                ..
            }
        ) {
            self.request.cancel();
            self.phase.set(PanelPhase::Idle);
        }
    }

    fn receive(self, request: Request, batch: Batch) -> Result<(), (Request, RequestError)> {
        let reset = matches!(request, Request::Reset);
        let focused = self.focus.get_untracked();
        let incoming = if !reset && matches!(focused, Focus::Previous | Focus::Next | Focus::Retry)
        {
            batch
                .pages
                .iter()
                .flat_map(|(_, page)| page.items.iter().map(|row| row.id))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        Discussion::observe(
            self.discussion.sent,
            self.topic,
            Vec::new(),
            batch.pages.iter().flat_map(|(_, page)| page.items.iter()),
        );
        self.thread
            .with(|thread| {
                for (number, replies) in batch.pages {
                    if (reset && number == request.page()) || thread.is_none() {
                        let depth = if self.shell.policy_untracked().is_tablet() {
                            self.shell
                                .preferences
                                .with_untracked(|p| p.comments.fold_depth)
                        } else {
                            DEFAULT_FOLD_DEPTH
                        };
                        let mut new = Thread::new(number, replies, depth)?;
                        new.ordered(self.order.get_untracked() != Order::Time);
                        *thread = Some(new);
                    } else if let Some(thread) = thread {
                        thread.receive(number, replies)?;
                    }
                }
                Ok::<_, RequestError>(())
            })
            .map_err(|error| (request, error))?;
        if reset || batch.location != Location::Ordinary {
            self.location.set(batch.location);
        }
        if let Location::Found(id) = batch.location {
            self.focus.set(Focus::Row(id));
        }
        self.rebuild();
        if let Some(error) = batch.paused
            && let Some(page) = self.next.get_untracked()
        {
            self.focus.set(Focus::Retry);
            return Err((Request::Page(page), error));
        }
        if batch.location == Location::More {
            self.focus.set(Focus::Next);
            self.reveal();
            return Ok(());
        }
        if matches!(batch.location, Location::Found(_)) {
            self.reveal();
        } else if matches!(
            focused,
            Focus::Previous | Focus::Next | Focus::Retry | Focus::Refresh
        ) {
            let id = self.rows.with_untracked(|rows| {
                rows.iter()
                    .find(|row| incoming.contains(&row.id))
                    .map(|r| r.id)
            });
            self.focus.set(Focus::Row(id.unwrap_or(self.root_id)));
            self.reveal();
        } else if self.shell.policy_untracked().shows_focus_ring() && focused.id().is_some() {
            self.reveal();
        }
        self.fill(match request {
            Request::Fill(_, remaining) => remaining,
            _ => FILL_PAGES,
        });
        Ok(())
    }

    fn failed(self, request: Request, error: RequestError) {
        log::warn!(
            "reply page {} failed ({})",
            request.page(),
            error.diagnostic()
        );
        let message = match error {
            RequestError::Unavailable(_)
                if self.loaded.get_untracked() > 0 && !matches!(request, Request::Reset) =>
            {
                "暂时无法加载更多回复".to_owned()
            }
            _ => describe(&error),
        };
        self.phase.set(PanelPhase::Failed { request, message });
        if matches!(
            self.focus.get_untracked(),
            Focus::Next | Focus::Previous | Focus::Retry
        ) {
            self.focus.set(Focus::Retry);
            self.reveal();
        }
    }

    fn shows_collapse(self) -> bool {
        !self.shell.policy().is_phone()
    }

    fn shows_collapse_untracked(self) -> bool {
        !self.shell.policy_untracked().is_phone()
    }

    fn has_footer_status(self) -> bool {
        if self.context.get().is_some() {
            return false;
        }
        match self.phase.get() {
            PanelPhase::Loading { pull: true, .. } => false,
            PanelPhase::Loading { pull: false, .. } | PanelPhase::Failed { .. } => true,
            PanelPhase::Idle | PanelPhase::Closed => {
                self.has_more() || self.rows.with(Vec::is_empty)
            }
        }
    }

    fn has_footer(self) -> bool {
        !self.overlay || self.shows_collapse() || self.has_footer_status()
    }

    fn supports_tree(self) -> bool {
        self.shell.policy().is_tablet() || self.shell.tv
    }

    fn supports_tree_untracked(self) -> bool {
        self.shell.policy_untracked().is_tablet() || self.shell.tv
    }

    fn rebuild(self) {
        let focus = self.focus.get_untracked();
        let order = self.order.get_untracked();
        let mode = match self.context.get_untracked() {
            Some(id) => ThreadMode::Context(id),
            None if order == Order::Tree && self.supports_tree_untracked() => ThreadMode::Tree,
            None => ThreadMode::List,
        };
        let old_index = if let Some(id) = focus.id() {
            self.rows
                .with(|rows| rows.iter().position(|row| row.id == id))
                .unwrap_or(0)
        } else {
            0
        };
        let Some((root, rows, loaded, previous, next)) = self.thread.with(|thread| {
            thread.as_mut().map(|thread| {
                if mode == ThreadMode::Tree
                    && let Some(id) = focus.id()
                    && id != self.root_id
                {
                    thread.reveal(id);
                }
                (
                    thread.root().clone(),
                    thread.rows(
                        if order == Order::Hot {
                            Sort::Hot
                        } else {
                            Sort::New
                        },
                        mode,
                    ),
                    thread.items().len(),
                    thread.previous(),
                    thread.next(),
                )
            })
        }) else {
            return;
        };
        if let Some(id) = focus.id()
            && id != self.root_id
            && !rows.iter().any(|row| row.id == id)
        {
            self.focus.set(
                rows.get(old_index.min(rows.len().saturating_sub(1)))
                    .map_or(Focus::Row(self.root_id), |row| Focus::Row(row.id)),
            );
        }
        self.root.set(root);
        self.loaded.set(loaded);
        self.rows.set(rows);
        self.previous.set(previous);
        self.next.set(next);
    }

    pub(super) fn apply(self, change: &Change) {
        if let Change::Deleted { id, .. } = change
            && *id == self.root_id
        {
            self.discussion.close_replies();
            return;
        }
        self.thread.with(|thread| {
            if let Some(thread) = thread {
                thread.apply(change);
            }
        });
        let posted = match change {
            Change::Posted {
                root: Some(root),
                row: Some(row),
            } if *root == self.root_id => Some(row.id),
            Change::Vote { .. } | Change::Pinned { .. } | Change::Deleted { .. } => None,
            _ => return,
        };
        if let Some(id) = posted {
            self.context.set(None);
            self.focus.set(Focus::Row(id));
        }
        self.rebuild();
        if posted.is_some() || self.shell.policy_untracked().shows_focus_ring() {
            self.reveal();
        }
    }

    pub(super) fn remove_author(self, uid: NonZeroU64) {
        let changed = self.thread.with(|thread| {
            thread
                .as_mut()
                .is_some_and(|thread| thread.remove_author(uid))
        });
        if changed {
            self.rebuild();
        }
    }

    fn reveal(self) {
        let focus = self.focus.get_untracked();
        let start = self.start.get_untracked();
        let index = match focus {
            Focus::Row(id) | Focus::Action(id, _) if id != self.root_id => {
                let Some(i) = self
                    .rows
                    .with_untracked(|rows| rows.iter().position(|row| row.id == id))
                else {
                    return;
                };
                start + 2 + i
            }
            Focus::Retry | Focus::Next | Focus::End => {
                if !untracked(|| self.has_footer()) {
                    return;
                }
                start + 2 + self.rows.with_untracked(Vec::len)
            }
            Focus::Close | Focus::Order(_) | Focus::Refresh | Focus::Previous => start + 1,
            _ => start,
        };
        let align = if index == start {
            0.
        } else if index == start + 1 {
            0.12
        } else {
            0.4
        };
        self.list
            .scroll_to_index(index as u32, Percentage(align), px(0.), false);
    }

    pub(super) fn restore(self) {
        if !self.only_text && !self.overlay {
            self.list.scroll_to_index(
                self.start.get_untracked() as u32,
                Percentage(0.15),
                px(0.),
                false,
            );
        }
    }

    pub(super) fn menu_row(self, id: NonZeroU64) -> Option<Comment> {
        let row = self.comment(id)?;
        if self.discussion.sharing.is_some() {
            self.focus.set(Focus::Row(id));
        }
        Some(row)
    }

    fn comment(self, id: NonZeroU64) -> Option<Comment> {
        if id == self.root_id {
            return Some(self.root.get_untracked());
        }
        self.thread.with(|thread| {
            thread
                .as_ref()?
                .items()
                .iter()
                .find(|row| row.id == id)
                .cloned()
        })
    }

    fn with_parent<T>(self, row: &Comment, f: impl FnOnce(&Comment) -> T) -> Option<T> {
        let id = row
            .parent
            .filter(|&id| id != self.root_id && id != row.id)?;
        self.thread.with(|thread| {
            thread
                .as_ref()?
                .items()
                .iter()
                .find(|parent| parent.id == id)
                .map(f)
        })
    }

    fn horizontal(self, id: NonZeroU64, current: Focus, forward: bool) -> Option<Focus> {
        let writable = self.writable();
        let quote = self.context.get_untracked().is_none()
            && id != self.root_id
            && self
                .comment(id)
                .and_then(|row| self.with_parent(&row, |_| ()))
                .is_some();
        let branch = self
            .rows
            .with_untracked(|rows| rows.iter().any(|row| row.id == id && row.branch));
        let mut controls = [
            Some(Focus::Row(id)),
            quote.then_some(Focus::Action(id, Action::Context)),
            writable.then_some(Focus::Action(id, Action::Like)),
            writable.then_some(Focus::Action(id, Action::Reply)),
            writable.then_some(Focus::Action(id, Action::Dislike)),
            branch.then_some(Focus::Action(id, Action::Branch)),
        ]
        .into_iter()
        .flatten();
        if !forward {
            return controls.rev().skip_while(|f| *f != current).nth(1);
        }
        controls.find(|f| *f == current)?;
        controls.next()
    }

    pub(super) fn writable(self) -> bool {
        self.login.with(|login| login.is_some())
    }

    fn login(self) {
        if let Some(login) = self.login.get() {
            login();
        }
    }

    fn back(self) {
        if self.expanded.get_untracked().is_some() && !self.only_text {
            self.collapse();
        } else if let Some(id) = self.context.get_untracked() {
            self.context.set(None);
            self.focus.set(Focus::Row(id));
            self.rebuild();
            self.reveal();
        } else {
            self.discussion.close_replies();
        }
    }

    fn has_more(self) -> bool {
        self.next.get().is_some()
            || (self.order.get() != Order::Time && self.previous.get().is_some())
    }

    fn show_refresh(self) -> bool {
        !self.shell.tv
    }

    fn activate(self, focus: Focus) {
        match focus {
            Focus::Close | Focus::End => self.back(),
            Focus::Order(order) => {
                if order == Order::Tree && !self.supports_tree_untracked() {
                    return;
                }
                if self.order.get_untracked() != order {
                    self.stop_fill();
                    self.order.set(order);
                    self.thread.with(|thread| {
                        if let Some(thread) = thread {
                            thread.ordered(order != Order::Time);
                            if order == Order::Tree
                                && let Location::Found(id) = self.location.get_untracked()
                            {
                                thread.reveal(id);
                            }
                        }
                    });
                    self.rebuild();
                    self.fill(FILL_PAGES);
                }
            }
            Focus::Next
                if self.order.get_untracked() != Order::Time
                    && self.location.get_untracked() != Location::More =>
            {
                self.fill(FILL_PAGES)
            }
            Focus::Previous | Focus::Next => {
                let page = if focus == Focus::Previous {
                    self.previous
                } else {
                    self.next
                };
                if let Some(page) = page.get_untracked() {
                    self.fetch(Request::Page(page));
                }
            }
            Focus::Refresh => {
                self.stop_fill();
                self.fetch(Request::Reset);
            }
            Focus::Retry => self.fetch(self.phase.with_untracked(PanelPhase::retry_request)),
            Focus::Row(id) => {
                if let Some(row) = self.comment(id) {
                    self.expand(row);
                }
            }
            Focus::Action(id, action) => {
                let Some(row) = self.comment(id) else { return };
                match action {
                    Action::Branch => {
                        self.thread.with(|thread| {
                            if let Some(thread) = thread {
                                thread.toggle(id);
                            }
                        });
                        self.rebuild();
                        self.reveal();
                    }
                    Action::Context => {
                        self.stop_fill();
                        if self.phase.with_untracked(PanelPhase::is_loading)
                            || self.with_parent(&row, |_| ()).is_none()
                        {
                            return;
                        }
                        self.context.set(Some(id));
                        self.focus.set(Focus::Row(id));
                        self.rebuild();
                        self.reveal();
                    }
                    Action::Reply => self
                        .discussion
                        .reply(Some(self.root_id), &row, move || self.login()),
                    Action::Like | Action::Dislike => self.discussion.write(
                        Edit::Vote {
                            id,
                            previous: row.vote,
                            button: if action == Action::Like {
                                Vote::Like
                            } else {
                                Vote::Dislike
                            },
                        },
                        None,
                        move || self.login(),
                    ),
                }
            }
        }
    }

    pub(super) fn key(self, key: &str) {
        if self.phase.with_untracked(PanelPhase::is_closed) || lifecycle() == Lifecycle::Background
        {
            return;
        }
        self.shell.note_key_event(key);
        if key == "back" {
            self.back();
            return;
        }
        if let Some(full) = self.expanded.get_untracked() {
            match key {
                "ok" | "right" | "menu" => {
                    if !self.choices(&full) {
                        self.key("back");
                    }
                }
                "left" => self.key("back"),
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
        let current = self.focus.get_untracked();
        let context = self.context.get_untracked().is_some();
        let root = Focus::Row(self.root_id);
        let previous = !context
            && self.previous.get_untracked().is_some()
            && self.order.get_untracked() == Order::Time;
        let next = !context
            && untracked(|| self.has_more())
            && self.phase.with_untracked(|p| matches!(p, PanelPhase::Idle));
        let retry = !context && self.phase.with_untracked(|p| p.error().is_some());
        let controls = if context {
            Focus::Close
        } else {
            Focus::Order(self.order.get_untracked())
        };
        let last = || {
            self.rows
                .with_untracked(|rows| rows.last().map_or(controls, |row| Focus::Row(row.id)))
        };
        let end = self.shows_collapse_untracked();
        let last_order = if self.supports_tree_untracked() {
            Order::Tree
        } else {
            Order::Hot
        };
        let target = match (current, key) {
            (_, "ok") => return self.activate(current),
            (Focus::Close, "left") if !context && self.show_refresh() => Focus::Refresh,
            (Focus::Close | Focus::Refresh, "left") if !context => Focus::Order(last_order),
            (Focus::Order(Order::Time), "right") | (Focus::Order(Order::Tree), "left") => {
                Focus::Order(Order::Hot)
            }
            (Focus::Order(Order::Hot), "left") => Focus::Order(Order::Time),
            (Focus::Order(Order::Hot), "right") if self.supports_tree_untracked() => {
                Focus::Order(Order::Tree)
            }
            (Focus::Order(Order::Hot), "right") if self.show_refresh() => Focus::Refresh,
            (Focus::Order(Order::Hot), "right") => Focus::Close,
            (Focus::Order(Order::Tree), "right") if self.show_refresh() => Focus::Refresh,
            (Focus::Order(Order::Tree) | Focus::Refresh, "right") => Focus::Close,
            (Focus::Order(_) | Focus::Refresh | Focus::Close, "up" | "pageUp") => root,
            (Focus::Previous, "up" | "pageUp") => controls,
            (Focus::Next | Focus::Retry | Focus::End, "up") => last(),
            (Focus::Next | Focus::Retry, "right") if end => Focus::End,
            (Focus::End, "left") if next => Focus::Next,
            (Focus::End, "left") if retry => Focus::Retry,
            (Focus::Next | Focus::Retry | Focus::End, "down") if self.writable() => {
                return self.discussion.focus_editor(true);
            }
            (Focus::Row(id) | Focus::Action(id, _), "left" | "right") => {
                let Some(next) = self.horizontal(id, current, key == "right") else {
                    return;
                };
                next
            }
            (
                Focus::Row(_)
                | Focus::Action(..)
                | Focus::Previous
                | Focus::Order(_)
                | Focus::Refresh
                | Focus::Close,
                "up" | "down" | "pageUp" | "pageDown",
            ) => {
                let forward = matches!(key, "down" | "pageDown");
                let step = if key.starts_with("page") { 5 } else { 1 };
                let position = self.rows.with_untracked(|rows| {
                    current
                        .id()
                        .and_then(|id| rows.iter().position(|row| row.id == id))
                });
                if current.id() == Some(self.root_id) {
                    if !forward {
                        return;
                    }
                    controls
                } else if !forward && position == Some(0) {
                    if previous { Focus::Previous } else { controls }
                } else if forward && position.is_none() && previous && current != Focus::Previous {
                    Focus::Previous
                } else if let Some(row) = self.rows.with_untracked(|rows| {
                    let index = match position {
                        None => 0,
                        Some(i) if !forward => i.saturating_sub(step),
                        Some(i) if i + 1 < rows.len() => (i + step).min(rows.len() - 1),
                        _ => return None,
                    };
                    rows.get(index).copied()
                }) {
                    Focus::Row(row.id)
                } else if next {
                    Focus::Next
                } else if retry {
                    Focus::Retry
                } else if end {
                    Focus::End
                } else if self.writable() {
                    return self.discussion.focus_editor(true);
                } else {
                    return;
                }
            }
            (_, "menu") if !context => {
                self.activate(if retry { Focus::Retry } else { Focus::Refresh });
                return;
            }
            _ => return,
        };
        self.focus.set(target);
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
        let follow = self.discussion.links.follow;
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
        let mut extra = self.discussion.copy_actions(&full.row, Some(self.root_id));
        extra.extend(self.discussion.management_actions(
            &full.row,
            Some(self.root_id),
            move || self.login(),
        ));
        self.discussion.links.content_menu(
            &full.body.choices,
            author.id.map(|id| (id, author.name.as_str())),
            &full.photos,
            None,
            extra,
        )
    }

    fn focused(self, focus: Focus) -> bool {
        kit::focus::shows_focus(
            self.shell.policy(),
            self.focus.get() == focus
                && self.expanded.get().is_none()
                && !self.discussion.links.visible(),
        )
    }

    fn full_text(self, full: Arc<Full>, phone: bool) -> View {
        let row = &full.row;
        let tv = self.shell.tv;
        let font = if tv { 19. } else { 16. };
        let has_menu = self.discussion.sharing.is_some()
            || self.writable()
            || !full.photos.is_empty()
            || !full.body.choices.is_empty()
            || (self.discussion.links.follow && row.author.id.is_some());
        let menu_label = if self.discussion.sharing.is_some() || self.writable() {
            "评论操作"
        } else {
            "相关内容"
        };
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
        crate::kit::back::page(view())
            .test_id("full-comment")
            .absolute()
            .inset_0()
            .bg(BG)
            .flex_col()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(5.))
                    .bg(BAR)
                    .flex_none()
                    .child(label(row.author.name.clone(), font, ACCENT).flex_1())
                    .child(has_menu.then(|| {
                        view()
                            .h(px(46.))
                            .px(px(7.))
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label(menu_label)
                            .test_id("comment-links")
                            .border_1()
                            .rounded(px(7.))
                            .border_color(move || {
                                if self.shell.keys.get() {
                                    ACCENT.rgba()
                                } else {
                                    transparent()
                                }
                            })
                            .on_press(move || {
                                self.choices(&menu);
                            })
                            .child(label(menu_label, font - 1., PRIMARY))
                    }))
                    .child(crate::kit::controls::sized_icon_button(
                        self.shell.ui_ctx,
                        CLOSE,
                        "关闭全文",
                        44.,
                        move || !has_menu,
                        || false,
                        move || self.back(),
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
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        row.author
                                            .level
                                            .and_then(crate::kit::user_level)
                                            .map(|level| level.view(font - 2.)),
                                    )
                                    .child(
                                        label(meta.join("  ·  "), font - 2., MUTED)
                                            .min_w_0()
                                            .flex_shrink(1.),
                                    ),
                            )
                            .child(self.discussion.links.prose(&full.body, font + 1.))
                            .child((!full.photos.is_empty()).then(|| {
                                self.discussion
                                    .links
                                    .gallery_grid(&full.photos, if tv { 105. } else { 91. })
                            })),
                    ),
            )
    }
}
