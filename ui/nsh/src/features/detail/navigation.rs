//! Preserve navigation state without retaining a view, decoder, task or signed stream.
use std::{collections::VecDeque, num::NonZeroU64, rc::Rc};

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

#[derive(Default)]
pub(crate) struct ReturnPath {
    parents: VecDeque<Previous>,
    skip_progress: bool,
    start_audio: bool,
    follow: Option<FollowResume>,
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
    pub current: Signal<Option<Target>>,
    path: Stored<ReturnPath>,
    restoring: Stored<Option<Previous>>,
    pub(super) plain_collection: Signal<bool>,
    pub(super) playlist: player::Playlist,
}

impl Navigation {
    pub fn new() -> Self {
        Self {
            current: signal_with(None, SignalEquals::Never),
            departure: stored(None),
            path: stored(ReturnPath::default()),
            restoring: stored(None),
            plain_collection: signal(false),
            playlist: player::Playlist::new(),
        }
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
        self.current.set(None);
        (!path.parents.is_empty()).then_some(path)
    }

    fn capture(self) {
        self.path.with(|p| p.start_audio = false);
        if let Some(hook) = self.departure.replace(None)
            && let Some(Some(previous)) = hook.try_with(|f| f())
        {
            self.path.with(|path| path.push(previous));
        }
        if self.playlist.transfer.replace(None).is_some_and(|t| t.full) {
            host_post("giligili.fullscreen", Value::Bool(false));
        }
        self.playlist.queue.replace(None);
        self.restoring.replace(None);
    }

    pub fn start(self, target: Target) {
        self.begin(target, ReturnPath::default(), None);
    }

    pub fn resume_season(self, id: NonZeroU64, resume: FollowResume) {
        self.begin(
            Target::Series(SeasonLink::Season(id)),
            ReturnPath {
                follow: Some(resume),
                ..Default::default()
            },
            None,
        );
    }

    pub(super) fn take_follow(self) -> Option<FollowResume> {
        self.path.with(|path| path.follow.take())
    }

    pub fn listen(self, target: Target) {
        self.begin(
            target,
            ReturnPath {
                start_audio: true,
                ..Default::default()
            },
            None,
        );
    }

    pub(super) fn take_audio_start(self) -> bool {
        self.path.with(|path| std::mem::take(&mut path.start_audio))
    }

    /// The whole detail path, including re-tries, next episodes, related
    /// links and returning from an author page, shares the launch choice.
    pub fn without_progress(self, target: Target) {
        self.begin(
            target,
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

    fn begin(self, target: Target, path: ReturnPath, queue: Option<Queue>) {
        self.playlist.queue.replace(queue);
        self.playlist.transfer.replace(None);
        self.path.replace(path);
        self.replace(target);
    }

    pub fn read(self, document: Arc<mobile_client::article::Document>) {
        let source = document.source;
        self.playlist.queue.replace(None);
        self.playlist.transfer.replace(None);
        self.path.replace(ReturnPath::default());
        self.restoring
            .replace(Some(Previous::Article(article::Location::start(document))));
        self.current.set(Some(Target::Reading(source)));
    }

    pub fn start_queue(self, queue: Queue) {
        let path = ReturnPath {
            start_audio: queue.start_audio(),
            ..Default::default()
        };
        self.begin(queue.target(), path, Some(queue));
    }

    pub(super) fn take(self) -> Option<Previous> {
        self.restoring.replace(None)
    }

    pub(super) fn replace(self, target: Target) {
        self.restoring.replace(None);
        self.current.set(Some(target));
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
            self.current.set(None);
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
        if self.playlist.transfer.replace(None).is_some_and(|t| t.full) {
            host_post("giligili.fullscreen", Value::Bool(false));
        }
        let mut resume = self.path.with(|history| {
            let item = history.parents.pop_back();
            if item.is_none() {
                history.skip_progress = false;
                history.start_audio = false;
            }
            item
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
        self.restoring.replace(resume);
        self.current.set(target);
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
        let target = self.nav.current.get_untracked()?;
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
            self.nav
                .playlist
                .transfer
                .replace(Some(player::Transfer::manual(
                    previous.player.clone(),
                    self.shell.sleep,
                    previous.drawer.is_some(),
                )));
            self.nav
                .path
                .with(|path| path.push(Previous::Video(Box::new(previous))));
            self.nav.playlist.queue.replace(Some(queue));
            self.nav.replace(target);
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
            self.nav.current.set(None);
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
