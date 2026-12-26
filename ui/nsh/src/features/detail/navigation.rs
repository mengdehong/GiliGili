//! Preserve navigation state without retaining a view, decoder, task or signed stream.
use std::{cell::RefCell, collections::VecDeque, num::NonZeroU64, rc::Rc};

use app_core::pgc_browse::FollowResume;
use mobile_client::playlist::Queue;

use super::*;

const MAX_PARENTS: usize = 5;
const MAX_RELATED: usize = 128;

pub(super) struct Bookmark {
    pub target: Target,
    pub data: Arc<Detail>,
    pub player: player::Checkpoint,
    pub queue: Option<Queue>,
    pub tab: Tab,
    pub sidebar: Option<SplitSidebar>,
    pub before_notes: Tab,
    pub focus: Focus,
    pub drawer: Option<player::DrawerBookmark>,
    pub related: Vec<Card>,
    pub sort: Sort,
    pub notes: Option<notes::Saved>,
    pub offset: f32,
    pub related_offset: f32,
    pub main_offset: f32,
    pub reading: bool,
    pub expanded: bool,
    pub timeline_open: bool,
    pub anchor: Option<app_core::links::CommentAnchor>,
}

pub(super) enum Previous {
    Video(Box<Bookmark>),
    Article(article::Location),
}

#[derive(Clone)]
pub(in crate::features) struct RestorePayload(Rc<RefCell<Option<Previous>>>);

impl RestorePayload {
    fn new(previous: Previous) -> Self {
        Self(Rc::new(RefCell::new(Some(previous))))
    }

    pub(super) fn take(&self) -> Option<Previous> {
        self.0.borrow_mut().take()
    }
}

#[derive(Clone)]
pub(crate) enum LaunchMode {
    Fresh {
        start_audio: bool,
        follow: Option<FollowResume>,
    },
    Transfer(Rc<RefCell<Option<player::Transfer>>>),
}

impl LaunchMode {
    fn fresh(start_audio: bool, follow: Option<FollowResume>) -> Self {
        Self::Fresh {
            start_audio,
            follow,
        }
    }

    fn transfer(transfer: player::Transfer) -> Self {
        Self::Transfer(Rc::new(RefCell::new(Some(transfer))))
    }

    fn unconsumed_fullscreen_transfer(&self) -> bool {
        match self {
            Self::Fresh { .. } => false,
            Self::Transfer(slot) => slot.borrow().as_ref().is_some_and(|t| t.full),
        }
    }
}

#[derive(Clone)]
pub(crate) enum DetailRoute {
    Closed,
    Open {
        target: Target,
        launch: LaunchMode,
        queue: Rc<RefCell<Option<Queue>>>,
        skip_progress: bool,
    },
    Restoring {
        target: Target,
        previous: RestorePayload,
        skip_progress: bool,
    },
}

impl DetailRoute {
    pub(crate) fn is_open(&self) -> bool {
        match self {
            Self::Closed => false,
            Self::Open { .. } | Self::Restoring { .. } => true,
        }
    }

    pub(crate) fn target(&self) -> Option<&Target> {
        match self {
            Self::Closed => None,
            Self::Open { target, .. } | Self::Restoring { target, .. } => Some(target),
        }
    }

    fn unconsumed_fullscreen_transfer(&self) -> bool {
        match self {
            Self::Open { launch, .. } => launch.unconsumed_fullscreen_transfer(),
            Self::Closed | Self::Restoring { .. } => false,
        }
    }
}

#[derive(Default)]
pub(crate) struct ReturnPath {
    parents: VecDeque<Previous>,
    skip_progress: bool,
}

impl ReturnPath {
    fn push(&mut self, next: Previous) {
        if self.parents.len() == MAX_PARENTS {
            self.parents.pop_front();
        }
        self.parents.push_back(next);
    }
}

type Departure = Stored<Box<dyn Fn() -> Option<Previous>>>;

#[derive(Clone, Copy)]
pub(crate) struct Navigation {
    departure: Stored<Option<Departure>>,
    pub route: Signal<DetailRoute>,
    path: Stored<ReturnPath>,
    pub(super) plain_collection: Signal<bool>,
    pub(super) playlist: player::Playlist,
}

impl Navigation {
    pub fn new() -> Self {
        Self {
            route: signal_with(DetailRoute::Closed, SignalEquals::Never),
            departure: stored(None),
            path: stored(ReturnPath::default()),
            plain_collection: signal(false),
            playlist: player::Playlist::new(),
        }
    }

    pub fn is_open(self) -> bool {
        self.route.with(DetailRoute::is_open)
    }

    pub fn is_open_untracked(self) -> bool {
        self.route.with_untracked(DetailRoute::is_open)
    }

    pub fn current_target_untracked(self) -> Option<Target> {
        self.route.with_untracked(|r| r.target().cloned())
    }

    fn set_route(self, next: DetailRoute) {
        if self
            .route
            .with_untracked(DetailRoute::unconsumed_fullscreen_transfer)
        {
            host_post("giligili.fullscreen", Value::Bool(false));
        }
        self.route.set(next);
    }

    // A page owns this hook. During a load or after disposal try_with
    // deliberately produces no bookmark and retains no prior view.
    fn on_departure(self, capture: impl Fn() -> Option<Previous> + 'static) {
        self.departure.replace(Some(stored(Box::new(capture))));
    }

    pub fn on_leave(self, leave: impl Fn() + 'static) {
        self.on_departure(move || {
            leave();
            None
        });
    }

    pub(super) fn article_departure(self, capture: impl Fn() -> article::Location + 'static) {
        self.on_departure(move || Some(Previous::Article(capture())));
    }

    pub fn follow_incoming(
        self,
        target: Target,
        grid: impl FnOnce(catalog::Browse, Option<ReturnPath>),
    ) {
        if let Some(route) = target.grid() {
            grid(route, self.depart());
        } else {
            self.capture();
            self.replace(target);
        }
    }

    pub(in crate::features) fn depart(self) -> Option<ReturnPath> {
        self.capture();
        let path = self.path.replace(ReturnPath::default());
        self.set_route(DetailRoute::Closed);
        (!path.parents.is_empty()).then_some(path)
    }

    fn capture(self) {
        if let Some(hook) = self.departure.replace(None)
            && let Some(Some(previous)) = hook.try_with(|f| f())
        {
            self.path.with(|path| path.push(previous));
        }
        self.playlist.queue.replace(None);
    }

    pub fn start(self, target: Target) {
        self.begin(
            target,
            LaunchMode::fresh(false, None),
            ReturnPath::default(),
            None,
        );
    }

    pub fn resume_season(self, id: NonZeroU64, resume: FollowResume) {
        self.begin(
            Target::Series(SeasonLink::Season(id)),
            LaunchMode::fresh(false, Some(resume)),
            ReturnPath::default(),
            None,
        );
    }

    pub fn listen(self, target: Target) {
        self.begin(
            target,
            LaunchMode::fresh(true, None),
            ReturnPath::default(),
            None,
        );
    }

    /// The whole detail path, including re-tries, next episodes, related
    /// links and returning from an author page, shares the launch choice.
    pub fn without_progress(self, target: Target) {
        self.begin(
            target,
            LaunchMode::fresh(false, None),
            ReturnPath {
                skip_progress: true,
                ..Default::default()
            },
            None,
        );
    }

    pub(super) fn opened_from_drawer(self) -> bool {
        self.path.with(|path| {
            matches!(path.parents.back(), Some(Previous::Video(parent)) if parent.drawer.is_some())
        })
    }

    pub(super) fn skip_progress(self) -> bool {
        self.path.with(|path| path.skip_progress)
    }

    fn begin(self, target: Target, launch: LaunchMode, path: ReturnPath, queue: Option<Queue>) {
        let skip_progress = path.skip_progress;
        self.playlist.queue.replace(None);
        self.path.replace(path);
        self.set_route(DetailRoute::Open {
            target,
            launch,
            queue: Rc::new(RefCell::new(queue)),
            skip_progress,
        });
    }

    pub fn read(self, document: Arc<mobile_client::article::Document>) {
        let source = document.source;
        self.playlist.queue.replace(None);
        self.path.replace(ReturnPath::default());
        self.set_route(DetailRoute::Restoring {
            target: Target::Reading(source),
            previous: RestorePayload::new(Previous::Article(article::Location::start(document))),
            skip_progress: false,
        });
    }

    pub fn start_queue(self, queue: Queue) {
        let start_audio = queue.start_audio();
        let target = queue.target();
        self.begin(
            target,
            LaunchMode::fresh(start_audio, None),
            ReturnPath::default(),
            Some(queue),
        );
    }

    pub(super) fn replace(self, target: Target) {
        self.set_route(DetailRoute::Open {
            target,
            launch: LaunchMode::fresh(false, None),
            queue: Rc::new(RefCell::new(None)),
            skip_progress: self.skip_progress(),
        });
    }

    pub(super) fn replace_with_transfer(self, target: Target, transfer: player::Transfer) {
        self.set_route(DetailRoute::Open {
            target,
            launch: LaunchMode::transfer(transfer),
            queue: Rc::new(RefCell::new(None)),
            skip_progress: self.skip_progress(),
        });
    }

    pub(super) fn follow_article(
        self,
        location: article::Location,
        target: Target,
        grid_link: GridLink,
    ) {
        self.path
            .with(|path| path.push(Previous::Article(location)));
        self.follow_target(target, grid_link);
    }

    fn follow_target(self, target: Target, grid_link: GridLink) {
        if let Some(route) = target.grid() {
            let path = self.path.replace(ReturnPath::default());
            self.set_route(DetailRoute::Closed);
            grid_link.get()(route, path);
        } else {
            self.replace(target);
        }
    }

    pub fn restore(self, path: ReturnPath) {
        self.path.replace(path);
        self.pop();
    }

    pub fn pop(self) {
        let (mut resume, skip_progress) = self.path.with(|history| {
            let item = history.parents.pop_back();
            if item.is_none() {
                history.skip_progress = false;
            }
            (item, history.skip_progress)
        });
        let (target, queue) = match &mut resume {
            Some(Previous::Video(bookmark)) => {
                (Some(bookmark.target.clone()), bookmark.queue.take())
            }
            Some(Previous::Article(location)) => {
                (Some(Target::Reading(location.document.source)), None)
            }
            None => (None, None),
        };
        self.playlist.queue.replace(queue);
        let next = match (target, resume) {
            (Some(target), Some(previous)) => DetailRoute::Restoring {
                target,
                previous: RestorePayload::new(previous),
                skip_progress,
            },
            _ => DetailRoute::Closed,
        };
        self.set_route(next);
    }
}

pub(super) type GridLink = Stored<Rc<dyn Fn(catalog::Browse, ReturnPath)>>;

impl Details {
    pub(super) fn bind_departure(self) {
        self.nav.on_departure(move || {
            if let Some(bookmark) = self.bookmark(self.focus.get_untracked()) {
                Some(Previous::Video(Box::new(bookmark)))
            } else {
                self.player.leave();
                None
            }
        });
    }

    fn bookmark(self, focus: Focus) -> Option<Bookmark> {
        let target = self.nav.current_target_untracked()?;
        let data = self.data.get();
        if data.local().is_some() {
            return None;
        }
        let drawer = self.player.drawer_bookmark(|tab| {
            let row = self.drawer_row(tab).get_untracked();
            match tab {
                FullscreenDrawerTab::Related if row >= MAX_RELATED => None,
                FullscreenDrawerTab::Comments => None,
                _ => Some(row),
            }
        });
        let state = Bookmark {
            target,
            data,
            player: self.player.checkpoint(),
            queue: self.nav.playlist.queue.replace(None),
            tab: self.tab.get_untracked(),
            sidebar: untracked(|| self.split_available().then(|| self.split.layout())),
            before_notes: self.before_notes.get(),
            focus: if drawer.is_some() {
                self.focus.get_untracked()
            } else {
                focus
            },
            drawer,
            related: self
                .related
                .with_untracked(|rows| rows.iter().take(MAX_RELATED).cloned().collect()),
            sort: self.discussion.sort.get_untracked(),
            notes: self.workspace.notes().and_then(notes::Panel::save),
            offset: self.scroll.get().offset.y.0,
            related_offset: self.recommendation_offset.get(),
            main_offset: self.main_offset.get(),
            reading: self.read_comments.get_untracked(),
            expanded: self.about_expanded.get_untracked(),
            timeline_open: self.timeline_open.get_untracked(),
            anchor: self.discussion.current_anchor().or_else(|| {
                if !self.inline.get_untracked().two_pane {
                    return None;
                }
                let index = if let Focus::MainComment(i) = focus {
                    i
                } else {
                    self.main_comment_start.get()
                };
                (index > 0)
                    .then(|| self.discussion.row_anchor(index))
                    .flatten()
            }),
        };
        self.player.leave();
        Some(state)
    }

    pub(super) fn play_collection(self, queue: Queue) {
        if let Some(previous) = self.bookmark(Focus::Row(0)) {
            let target = queue.target();
            let transfer = player::Transfer::manual(
                previous.player.clone(),
                self.shell.sleep,
                previous.drawer.is_some(),
            );
            self.nav
                .path
                .with(|path| path.push(Previous::Video(Box::new(previous))));
            self.nav.playlist.queue.replace(Some(queue));
            self.nav.replace_with_transfer(target, transfer);
        }
    }

    pub(super) fn follow(self, target: Target, index: usize) {
        let focus = if self.focus.get_untracked() == Focus::Recommendation(index) {
            Focus::Recommendation(index)
        } else {
            Focus::Row(index)
        };
        if let Some(previous) = self.bookmark(focus) {
            self.nav
                .path
                .with(|path| path.push(Previous::Video(Box::new(previous))));
            self.nav.replace(target);
        }
    }

    pub(super) fn author(self) -> Option<NonZeroU64> {
        let data = self.data.get();
        if data.is_upload() {
            data.video.owner_id
        } else {
            None
        }
    }

    pub(super) fn text_action(self, action: mobile_client::rich::Action) {
        match action {
            mobile_client::rich::Action::Jump(seconds) => {
                self.player.seek_to(seconds as f64);
            }
            mobile_client::rich::Action::Open(target) => {
                let Some(previous) = self.bookmark(self.focus.get_untracked()) else {
                    return;
                };
                self.nav
                    .path
                    .with(|path| path.push(Previous::Video(Box::new(previous))));
                self.nav.follow_target(target, self.grid_link);
            }
        }
    }

    pub(super) fn search_tag(self, term: String) {
        if let Some(previous) = self.bookmark(self.focus.get_untracked()) {
            let mut path = self.nav.path.replace(ReturnPath::default());
            path.push(Previous::Video(Box::new(previous)));
            self.nav.set_route(DetailRoute::Closed);
            self.grid_link.get()(
                catalog::Browse::Search(mobile_client::search::Query {
                    term,
                    ..Default::default()
                }),
                path,
            );
        }
    }

    pub(super) fn open_author(self) {
        if let Some(author) = self.author()
            && let Some(previous) = self.bookmark(Focus::Author)
        {
            self.nav
                .path
                .with(|path| path.push(Previous::Video(Box::new(previous))));
            self.nav
                .follow_target(Target::Creator(author.into()), self.grid_link);
        }
    }

    pub(super) fn restore(self, resume: Bookmark) {
        if !resume.related.is_empty() {
            self.related_state.set(RelatedState::Ready);
            self.related.set(resume.related);
        }
        if self.inline.get_untracked().two_pane {
            self.read_comments.set(resume.reading);
            if resume.main_offset > 0. {
                spawn(async move {
                    next_frame().await;
                    if resume.anchor.is_some() {
                        self.main_comments
                            .scroll_to_index(0, Percentage(0.), px(0.), false);
                    } else {
                        self.main_comments
                            .scroll_to_offset(px(resume.main_offset), false);
                    }
                });
            }
        }
        self.before_notes.replace(resume.before_notes);
        self.tab.set(resume.tab);
        self.about_expanded.set(resume.expanded);
        self.discussion.sort.set(resume.sort);
        self.focus
            .set(if matches!(resume.focus, Focus::Rail { .. }) {
                Focus::Player
            } else {
                resume.focus
            });
        if let Some(drawer) = resume.drawer {
            self.drawer_row(drawer.tab).set(drawer.row);
        }
        if let Some(panel) = self.workspace.notes() {
            panel.restore(resume.notes);
        }
        if resume.tab == Tab::Notes {
            self.show_notes();
        }
        if resume.tab == Tab::Comments
            || self.inline.get_untracked().two_pane && resume.anchor.is_some()
        {
            self.discussion.anchor.replace(resume.anchor);
            if resume.anchor.is_some() {
                if resume.tab == Tab::Comments {
                    self.focus.set(Focus::Row(0));
                } else if matches!(resume.focus, Focus::MainComment(_)) {
                    self.focus.set(Focus::MainComment(0));
                }
            }
            self.discussion.show();
        }
        let index = match resume.focus {
            Focus::Row(row)
                if matches!(resume.tab, Tab::Related | Tab::Collection | Tab::Notes) =>
            {
                Some(row.min(self.count().saturating_sub(1)))
            }
            _ => None,
        };
        spawn(async move {
            next_frame().await;
            if self.tab.get_untracked() != resume.tab || self.focus.get_untracked() != resume.focus
            {
                return;
            }
            if self.split_recommendations() || resume.tab == Tab::Related {
                let panel = if self.split_recommendations() {
                    self.recommendations
                } else {
                    self.panel
                };
                if let Focus::Recommendation(i) = resume.focus {
                    panel.scroll_to_index(i as u32, Percentage(0.4), px(0.), false);
                }
                if resume.related_offset > 0. {
                    panel.scroll_to_offset(px(resume.related_offset), false);
                }
            }
            if let Some(index) = index {
                self.focus.set(Focus::Row(index));
                if resume.tab != Tab::Related || resume.related_offset <= 0. {
                    self.panel
                        .scroll_to_index(index as u32, Percentage(0.4), px(0.), false);
                }
            } else if (resume.tab == Tab::About || self.split_recommendations())
                && resume.offset > 1.
            {
                self.panel.scroll_to_offset(px(resume.offset), false);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_route_carries_launch_and_restore_states_exhaustively() {
        let closed = DetailRoute::Closed;
        assert!(!closed.is_open());
        assert!(closed.target().is_none());
        assert!(!closed.unconsumed_fullscreen_transfer());

        let target = Target::Series(SeasonLink::Season(NonZeroU64::MIN));
        let open = DetailRoute::Open {
            target: target.clone(),
            launch: LaunchMode::fresh(true, None),
            queue: Rc::new(RefCell::new(None)),
            skip_progress: true,
        };
        assert!(open.is_open());
        assert!(open.target().is_some());
        assert!(!open.unconsumed_fullscreen_transfer());

        let restoring = DetailRoute::Restoring {
            target,
            previous: RestorePayload(Rc::new(RefCell::new(None))),
            skip_progress: false,
        };
        assert!(restoring.is_open());
        assert!(restoring.target().is_some());
        assert!(!restoring.unconsumed_fullscreen_transfer());
    }
}
