//! Preserve navigation state without retaining a view, decoder, task or signed stream.
use std::{cell::RefCell, collections::VecDeque, num::NonZeroU64, rc::Rc};

use app_core::pgc_browse::FollowResume;
use nsh_client::playlist::Queue;

use super::*;

const MAX_PARENTS: usize = 5;
const MAX_RELATED: usize = 128;

pub(super) struct Bookmark {
    pub target: Target,
    pub watch_later: bool,
    pub data: Arc<Detail>,
    pub player: player::Checkpoint,
    pub queue: Option<Queue>,
    pub tab: Tab,
    pub sidebar: Option<SplitSidebar>,
    pub theater_sidebar: Option<ui_model::player_sidebar::PlayerSidebar>,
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
    Reload(Target, Option<Box<Queue>>),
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
        watch_later: bool,
    },
    Transfer(Rc<RefCell<Option<player::Transfer>>>),
}

impl LaunchMode {
    fn fresh(start_audio: bool, follow: Option<FollowResume>, watch_later: bool) -> Self {
        Self::Fresh {
            start_audio,
            follow,
            watch_later,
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
    },
    Restoring {
        target: Target,
        previous: RestorePayload,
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
    forward: VecDeque<Previous>,
}

impl ReturnPath {
    pub(in crate::features) fn clear_forward(&mut self) {
        self.forward.clear();
    }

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
    pub(super) audio: Signal<Option<strip::Strip>>,
    pub audio_queue_open: Signal<bool>,
    path: Stored<ReturnPath>,
    pub(super) plain_collection: Signal<bool>,
    pub(super) playlist: player::Playlist,
    theater_continuation: Stored<Option<ui_model::player_sidebar::PlayerSidebar>>,
}

impl Navigation {
    pub fn new() -> Self {
        Self {
            route: signal_with(DetailRoute::Closed, SignalEquals::Never),
            departure: stored(None),
            audio: signal_with(None, SignalEquals::Never),
            audio_queue_open: signal(false),
            path: stored(ReturnPath::default()),
            plain_collection: signal(false),
            playlist: player::Playlist::new(),
            theater_continuation: stored(None),
        }
    }

    pub(super) fn set_theater_continuation(
        self,
        sidebar: Option<ui_model::player_sidebar::PlayerSidebar>,
    ) {
        self.theater_continuation.replace(sidebar);
    }

    pub(super) fn take_theater_continuation(
        self,
    ) -> Option<ui_model::player_sidebar::PlayerSidebar> {
        self.theater_continuation.replace(None)
    }

    pub fn is_open(self) -> bool {
        self.audio.get().is_none() && self.route.with(DetailRoute::is_open)
    }

    pub fn is_open_untracked(self) -> bool {
        self.audio.get_untracked().is_none() && self.route.with_untracked(DetailRoute::is_open)
    }

    pub fn current_target_untracked(self) -> Option<Target> {
        self.route.with_untracked(|r| r.target().cloned())
    }

    fn set_route(self, next: DetailRoute) {
        self.set_route_with_preview(next, None);
    }

    fn set_route_with_preview(self, next: DetailRoute, preview: Option<strip::AudioPreview>) {
        let start_audio = matches!(
            &next,
            DetailRoute::Open {
                launch: LaunchMode::Fresh {
                    start_audio: true,
                    ..
                },
                ..
            }
        );
        let transfer = matches!(
            &next,
            DetailRoute::Open {
                launch: LaunchMode::Transfer(_),
                ..
            }
        );
        if let Some(strip) = self.audio.get_untracked() {
            self.audio_queue_open.set(false);
            self.departure.replace(None);
            if transfer {
                self.audio.set(Some(strip::Strip::Loading {
                    switching: true,
                    preview: None,
                }));
            } else {
                if let Some(d) = strip.details() {
                    d.player.leave();
                }
                self.audio.set(start_audio.then_some(strip::Strip::Loading {
                    switching: false,
                    preview,
                }));
            }
        } else if start_audio {
            self.audio_queue_open.set(false);
            self.departure.replace(None);
            self.audio.set(Some(strip::Strip::Loading {
                switching: false,
                preview,
            }));
        }
        if self
            .route
            .with_untracked(DetailRoute::unconsumed_fullscreen_transfer)
        {
            crate::host::post(crate::host::FULLSCREEN, Value::Bool(false));
        }
        if matches!(next, DetailRoute::Open { .. }) {
            self.clear_forward();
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
        listen: bool,
        grid: impl FnOnce(catalog::Browse, Option<ReturnPath>),
    ) {
        if let Some(route) = target.grid() {
            grid(route, self.depart());
        } else {
            self.capture();
            self.replace_with_mode(target, LaunchMode::fresh(listen, None, false));
        }
    }

    pub(in crate::features) fn depart(self) -> Option<ReturnPath> {
        self.capture();
        self.set_route(DetailRoute::Closed);
        self.take_path()
    }

    fn take_path(self) -> Option<ReturnPath> {
        let path = self.path.replace(ReturnPath::default());
        (!path.parents.is_empty() || !path.forward.is_empty()).then_some(path)
    }

    pub(in crate::features) fn take_forward(self) -> Option<ReturnPath> {
        if self.route.with_untracked(DetailRoute::is_open) {
            return None;
        }
        self.take_path()
    }

    pub(in crate::features) fn clear_forward(self) {
        self.path.with(ReturnPath::clear_forward);
    }

    pub(in crate::features) fn can_forward(self) -> bool {
        self.route
            .with(|_| self.path.with(|path| !path.forward.is_empty()))
    }

    pub(in crate::features) fn forward(self) -> bool {
        let Some(next) = self.path.with(|path| path.forward.pop_back()) else {
            return false;
        };
        self.capture();
        self.resume(Some(next));
        true
    }

    pub(in crate::features) fn return_to_grid(self) {
        self.path.with(|path| path.parents.clear());
        self.back_video();
    }

    pub(super) fn back_video(self) {
        let current = self.take_departure().or_else(|| {
            let target = self.current_target_untracked()?;
            Some(Previous::Reload(
                target,
                self.playlist.queue.replace(None).map(Box::new),
            ))
        });
        if let Some(current) = current {
            self.path.with(|path| {
                if path.forward.len() == MAX_PARENTS {
                    path.forward.pop_front();
                }
                path.forward.push_back(current);
            });
        }
        self.pop();
    }

    fn take_departure(self) -> Option<Previous> {
        self.departure.replace(None)?.try_with(|f| f())?
    }

    fn capture(self) {
        if let Some(previous) = self.take_departure() {
            self.path.with(|path| path.push(previous));
        }
        self.playlist.queue.replace(None);
    }

    pub fn close_audio(self) {
        if self.audio.get_untracked().is_some() {
            self.set_route(DetailRoute::Closed);
            self.path.replace(ReturnPath::default());
            self.playlist.queue.replace(None);
        }
    }

    pub fn start(self, target: Target) {
        self.begin(
            target,
            LaunchMode::fresh(false, None, false),
            ReturnPath::default(),
            None,
        );
    }

    pub fn start_watch_later(self, target: Target) {
        self.begin(
            target,
            LaunchMode::fresh(false, None, true),
            ReturnPath::default(),
            None,
        );
    }

    pub fn resume_season(self, id: NonZeroU64, resume: FollowResume) {
        self.begin(
            Target::Series(SeasonLink::Season(id)),
            LaunchMode::fresh(false, Some(resume), false),
            ReturnPath::default(),
            None,
        );
    }

    pub fn listen(self, target: Target, preview: Option<strip::AudioPreview>) {
        self.begin_with_preview(
            target,
            LaunchMode::fresh(true, None, false),
            ReturnPath::default(),
            None,
            preview,
        );
    }

    pub(super) fn opened_from_drawer(self) -> bool {
        self.path.with(|path| {
            matches!(path.parents.back(), Some(Previous::Video(parent)) if parent.drawer.is_some())
        })
    }

    fn begin(self, target: Target, launch: LaunchMode, path: ReturnPath, queue: Option<Queue>) {
        self.begin_with_preview(target, launch, path, queue, None);
    }

    fn begin_with_preview(
        self,
        target: Target,
        launch: LaunchMode,
        path: ReturnPath,
        queue: Option<Queue>,
        preview: Option<strip::AudioPreview>,
    ) {
        self.playlist.queue.replace(None);
        self.theater_continuation.replace(None);
        self.path.replace(path);
        self.set_route_with_preview(
            DetailRoute::Open {
                target,
                launch,
                queue: Rc::new(RefCell::new(queue)),
            },
            preview,
        );
    }

    pub fn read(self, document: Arc<nsh_client::article::Document>) {
        let source = document.source;
        self.playlist.queue.replace(None);
        self.path.replace(ReturnPath::default());
        self.set_route(DetailRoute::Restoring {
            target: Target::Reading(source),
            previous: RestorePayload::new(Previous::Article(article::Location::start(document))),
        });
    }

    pub fn start_queue(self, queue: Queue) {
        let start_audio = queue.start_audio();
        let preview = start_audio.then(|| {
            let current = queue.list().current();
            strip::AudioPreview {
                title: current.title().to_owned(),
                cover: current.cover_url(160),
            }
        });
        let watch_later = queue.watch_later;
        let target = queue.target();
        self.begin_with_preview(
            target,
            LaunchMode::fresh(start_audio, None, watch_later),
            ReturnPath::default(),
            Some(queue),
            preview,
        );
    }

    pub(super) fn replace(self, target: Target) {
        self.replace_with_mode(target, LaunchMode::fresh(false, None, false));
    }

    fn replace_with_mode(self, target: Target, launch: LaunchMode) {
        self.set_route(DetailRoute::Open {
            target,
            launch,
            queue: Rc::new(RefCell::new(None)),
        });
    }

    pub(super) fn replace_with_transfer(self, target: Target, transfer: player::Transfer) {
        self.replace_with_mode(target, LaunchMode::transfer(transfer));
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

    pub(super) fn search_article(
        self,
        location: article::Location,
        term: String,
        grid_link: GridLink,
    ) {
        let mut path = self.path.replace(ReturnPath::default());
        path.push(Previous::Article(location));
        self.set_route(DetailRoute::Closed);
        grid_link.get()(
            catalog::Browse::Search(nsh_client::search::Query {
                term,
                ..Default::default()
            }),
            path,
        );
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
        let previous = self.path.with(|history| history.parents.pop_back());
        self.resume(previous);
    }

    fn resume(self, mut resume: Option<Previous>) {
        let (target, queue) = match &mut resume {
            Some(Previous::Video(bookmark)) => {
                (Some(bookmark.target.clone()), bookmark.queue.take())
            }
            Some(Previous::Reload(target, queue)) => {
                (Some(target.clone()), queue.take().map(|q| *q))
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
            watch_later: self.watch_later,
            data,
            player: self.player.checkpoint(),
            queue: self.nav.playlist.queue.replace(None),
            tab: self.tab.get_untracked(),
            sidebar: untracked(|| self.split_available().then(|| self.split.layout())),
            theater_sidebar: self
                .player
                .is_theater_untracked()
                .then(|| self.theater.snapshot()),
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
        let focus = if self.phone_collection(self.tab.get_untracked()) {
            Focus::Tab(0)
        } else {
            Focus::Row(0)
        };
        if let Some(previous) = self.bookmark(focus) {
            self.nav
                .set_theater_continuation(previous.theater_sidebar.clone());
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
                .set_theater_continuation(previous.theater_sidebar.clone());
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

    pub(super) fn text_action(self, action: nsh_client::rich::Action) {
        match action {
            nsh_client::rich::Action::Jump(seconds) => {
                self.player.seek_to(seconds as f64);
            }
            nsh_client::rich::Action::Open(target) => {
                let Some(previous) = self.bookmark(self.focus.get_untracked()) else {
                    return;
                };
                self.nav
                    .path
                    .with(|path| path.push(Previous::Video(Box::new(previous))));
                self.nav.follow_target(target, self.grid_link);
            }
            nsh_client::rich::Action::Search(term) => {
                self.search_tag(term);
            }
            nsh_client::rich::Action::Web(url) => {
                if !self.shell.tv {
                    self.shell
                        .open_web(crate::features::web::WebRequest::link(url));
                }
            }
        }
    }

    pub(super) fn search_tag(self, term: String) {
        if let Some(previous) = self.bookmark(self.focus.get_untracked()) {
            let mut path = self.nav.path.replace(ReturnPath::default());
            path.push(Previous::Video(Box::new(previous)));
            self.nav.set_route(DetailRoute::Closed);
            self.grid_link.get()(
                catalog::Browse::Search(nsh_client::search::Query {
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
