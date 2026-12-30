use std::{num::NonZeroU64, rc::Rc};

use app_core::{
    accounts::{Identity, Purpose},
    feed::{Page as CardPage, RankCategory, Source},
    snapshots,
};
use gpui_kit::{App, Context, Task, Window};
use serde::{Deserialize, Serialize};
use ui_core::incognito::Incognito;
use ui_detail::SavedPlayback;
use ui_dynamics::FeedTab;
use ui_live::LiveVisit;
use ui_search::SavedSearch;

use super::{ArchivedRoute, Destination, InactiveRoute, Page, Route, Subpage};
use crate::{MainView, PageContent, Settings};

#[derive(Serialize, Deserialize)]
pub(crate) enum SavedRoute {
    Article(app_core::article::ArticleSource, Option<app_core::links::CommentAnchor>),
    Space(app_core::links::SpaceLink),
    Detail(Box<SavedPlayback>),
    Live(LiveVisit),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Session {
    page: Page,
    pub(crate) home: Option<(Source, RankCategory, CardPage)>,
    pub(crate) offset: f32,
    pub(crate) folder: Option<NonZeroU64>,
    dynamics: Option<FeedTab>,
    anchor: Option<(app_core::dynamics::DynamicId, f32)>,
    search: Option<SavedSearch>,
    pub(crate) screen: Option<ui_dynamics::Screen>,
    browse: Option<ui_core::navigation::BrowseSubpage>,
    route: Option<SavedRoute>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    accounts: [Identity; Purpose::ALL.len()],
    session: Session,
}

#[derive(Serialize, Deserialize)]
struct UpdatePlayback {
    version: String,
    accounts: [Identity; Purpose::ALL.len()],
    route: SavedRoute,
}

fn main_uid(selected: &[Identity; Purpose::ALL.len()]) -> Option<NonZeroU64> {
    match selected[Purpose::Main.index()] {
        Identity::Guest => None,
        Identity::Saved(uid) => Some(uid),
    }
}

fn snapshot(selected: &[Identity; Purpose::ALL.len()]) -> snapshots::Snapshot<Stored> {
    snapshots::session(main_uid(selected))
}

impl UpdatePlayback {
    fn take(
        store: &dyn snapshots::SnapshotStore,
        selected: [Identity; Purpose::ALL.len()],
    ) -> Option<SavedRoute> {
        let snapshot = snapshots::update_playback::<Self>(main_uid(&selected));
        let saved = snapshot.read(store).into_value()?;
        snapshot.remove(store);
        if saved.version != env!("CARGO_PKG_VERSION") || saved.accounts != selected {
            return None;
        }
        match saved.route {
            SavedRoute::Detail(detail) if detail.available() => Some(SavedRoute::Detail(detail)),
            SavedRoute::Live(visit) => Some(SavedRoute::Live(visit)),
            _ => None,
        }
    }
}

impl Session {
    pub(crate) fn read(
        store: &dyn snapshots::SnapshotStore,
        settings: &Settings,
        selected: [Identity; Purpose::ALL.len()],
        source: Source,
        restore: bool,
    ) -> Option<Self> {
        if !restore || settings.persistent_incognito {
            snapshots::update_playback::<UpdatePlayback>(main_uid(&selected)).remove(store);
            return None;
        }
        let playback = UpdatePlayback::take(store, selected);
        let stored = settings
            .navigation
            .resume_session
            .then(|| snapshot(&selected).read(store).into_value())
            .flatten()
            .filter(|stored| stored.accounts == selected);
        let mut session = match stored {
            Some(stored) => stored.session,
            None if playback.is_some() || settings.navigation.startup == Destination::Home => {
                Self::new(MainView::root_page(
                    settings.navigation.startup,
                    settings.navigation.first_home_tab(),
                    settings,
                ))
            }
            None => return None,
        };
        if matches!(&session.route, Some(SavedRoute::Detail(detail)) if !detail.available()) {
            session.route = None;
        }
        if playback.is_some() {
            session.route = playback;
        }
        if let Page::Home(tab) = session.page
            && settings.navigation.available_home_tab(tab) != tab
        {
            session.page = Page::Home(settings.navigation.first_home_tab());
            session.home = None;
        }
        if let Page::Home(tab) = session.page
            && session.home.as_ref().is_none_or(|(saved, ..)| *saved != source)
        {
            let uid = match selected[Purpose::Recommendations.index()] {
                Identity::Guest => None,
                Identity::Saved(uid) => Some(uid),
            };
            session.offset = 0.;
            session.home = crate::content::HomeFeed::cached(store, tab, source, uid)
                .map(|cards| (source, RankCategory::All, cards));
        }
        Some(session)
    }

    fn new(page: Page) -> Self {
        Self {
            page,
            route: None,
            home: None,
            folder: None,
            offset: 0.,
            dynamics: None,
            anchor: None,
            search: None,
            screen: None,
            browse: None,
        }
    }

    pub(crate) fn has_search_results(&self) -> bool {
        self.search.is_some()
    }

    pub(crate) fn page(&self) -> Page {
        self.page
    }
}

impl MainView {
    pub(crate) fn playback_for_update(&self, cx: &App) -> Option<SavedRoute> {
        if cx.global::<Incognito>().is_enabled() {
            return None;
        }
        match self.playback_route()? {
            Route::Detail { view, .. } => view
                .read(cx)
                .save_for_update(cx)
                .map(|detail| SavedRoute::Detail(Box::new(detail))),
            Route::Live { view, .. } => view.read(cx).save_for_update(cx).map(SavedRoute::Live),
            _ => None,
        }
    }

    pub(crate) fn save_session_on_quit(&mut self, version: Option<&str>, cx: &App) -> Option<Task<()>> {
        if cx.global::<Incognito>().is_enabled() {
            return None;
        }
        let saved = self.account_view.read(cx).snapshot().ok()?;
        let accounts = Purpose::ALL.map(|purpose| saved.selected(purpose));
        let update = version.and_then(|version| {
            let route = self.playback_for_update(cx).or_else(|| self.settings_playback.take())?;
            Some(UpdatePlayback { version: version.to_owned(), accounts, route })
        });
        let session = self
            .settings
            .navigation
            .resume_session
            .then(|| self.session(cx))
            .flatten();
        if session.is_none() && update.is_none() {
            return None;
        }
        let api = crate::application(cx);
        let revision = api.snapshots().revision();
        Some(cx.background_executor().spawn(async move {
            let store = api.snapshots();
            if let Some(update) = update {
                snapshots::update_playback(main_uid(&accounts)).write_at(store, revision, &update);
            }
            if let Some(session) = session {
                snapshot(&accounts).write_at(store, revision, &Stored { accounts, session });
            }
        }))
    }

    fn session(&self, cx: &App) -> Option<Session> {
        let detail = match self.history.current() {
            Route::Detail { view, .. } => view
                .read(cx)
                .save_session(cx)
                .map(|detail| SavedRoute::Detail(Box::new(detail))),
            Route::Live { view, .. } => Some(SavedRoute::Live(view.read(cx).visit())),
            Route::Article { view, .. } => {
                let (source, anchor) = view.read(cx).location();
                Some(SavedRoute::Article(source, anchor))
            }
            Route::Space { view, .. } => Some(SavedRoute::Space(view.read(cx).link())),
            _ => None,
        };
        let route = self
            .history
            .routes
            .range(..=self.history.current)
            .rev()
            .map(|visit| &visit.route)
            .find(|route| route.list_page().is_some() || matches!(route, Route::Dynamics { .. }));
        let page = match route {
            Some(Route::Dynamics { .. }) => Page::Section(Destination::Dynamics),
            Some(route) => route.list_page()?,
            None => Page::Home(self.last_home_tab),
        };
        let mut saved = Session::new(page);
        saved.route = detail;
        saved.browse = route.and_then(Route::browse_subpage);
        match route {
            Some(Route::Dynamics { view, .. }) => {
                saved.dynamics = view.read(cx).feed_tab();
                saved.anchor = view.read(cx).feed_anchor();
                saved.screen = Some(view.read(cx).screen(cx));
            }
            Some(Route::List(_, state)) => match &state.content {
                PageContent::HomeFeed(feed) => {
                    if let Page::Home(tab) = page {
                        saved.home = feed.borrow().save(tab);
                        saved.offset = state.scroll.offset().y.into();
                    }
                }
                PageContent::Favorites { view, .. } => {
                    saved.folder = view.read(cx).current_folder();
                    saved.offset = view.read(cx).session_offset();
                }
                PageContent::Library { view, .. } => saved.offset = view.read(cx).session_offset(),
                PageContent::Search { view, .. } => saved.search = view.read(cx).save_session(cx),
                _ => {}
            },
            _ => {}
        }
        Some(saved)
    }

    pub(crate) fn resume(&mut self, session: Session, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.current_page() {
            match &state.content {
                PageContent::Library { view, .. } => {
                    view.update(cx, |list, _| list.restore_offset(session.offset))
                }
                PageContent::Favorites { view, .. } => {
                    view.update(cx, |list, _| list.restore_offset(session.offset))
                }
                _ => {}
            }
        }
        if let Some(browse) = session.browse
            && browse.page() == session.page
        {
            self.history.remember_subpage(Subpage::Browse(browse));
        }
        if let Some(tab) = session.dynamics
            && let Route::Dynamics { view, .. } = self.history.current()
        {
            view.update(cx, |feed, _| feed.resume_tab(tab, session.anchor));
            self.history.remember_subpage(Subpage::Dynamics(tab));
        }
        if let Some(search) = session.search
            && let Some(view) = self.current_search()
        {
            view.update(cx, |view, cx| view.resume(search, window, cx));
        }
        if let Some(route) = session.route {
            let archived = match route {
                SavedRoute::Detail(detail) => ArchivedRoute::Detail(Rc::new(detail.into_visit(cx))),
                SavedRoute::Live(visit) => ArchivedRoute::Live(visit),
                SavedRoute::Space(link) => ArchivedRoute::Inactive(Rc::new(InactiveRoute::Space(link))),
                SavedRoute::Article(source, anchor) => {
                    ArchivedRoute::Inactive(Rc::new(InactiveRoute::Article(source, anchor)))
                }
            };
            self.history.push(Route::Archived(archived));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigation::HomeTab;
    use ui_core::snapshot::fixtures::Snapshots;

    fn pending_update(store: &Snapshots, version: &str) {
        let accounts = [Identity::Guest; Purpose::ALL.len()];
        let route = SavedRoute::Live(LiveVisit::Resume {
            room: NonZeroU64::MIN,
            theater: true,
            paused: true,
            muted: true,
            audio_only: false,
        });
        snapshots::update_playback(None)
            .write(store, &UpdatePlayback { accounts, version: version.to_owned(), route });
    }

    #[test]
    fn update_restores_playback_once_without_changing_the_startup_page() {
        let store = Snapshots::default();
        let accounts = [Identity::Guest; Purpose::ALL.len()];
        let mut settings = Settings::default();
        settings.navigation.startup = Destination::Dynamics;
        pending_update(&store, env!("CARGO_PKG_VERSION"));
        let read = || Session::read(&store, &settings, accounts, Source::Web, true);
        let session = read().unwrap();
        assert_eq!(session.page(), Page::Section(Destination::Dynamics));
        assert!(matches!(
            session.route,
            Some(SavedRoute::Live(LiveVisit::Resume { paused: true, muted: true, .. }))
        ));
        assert!(read().is_none());
    }

    #[test]
    fn skipped_or_mismatched_update_does_not_resume_on_a_later_launch() {
        let store = Snapshots::default();
        let accounts = [Identity::Guest; Purpose::ALL.len()];
        let mut settings = Settings::default();
        settings.navigation.startup = Destination::Dynamics;
        let mut other = accounts;
        other[Purpose::Playback.index()] = Identity::Saved(NonZeroU64::MIN);
        let version = env!("CARGO_PKG_VERSION");
        for (target, selected, restore, private) in [
            ("0.0.0", accounts, true, false),
            (version, other, true, false),
            (version, accounts, false, false),
            (version, accounts, true, true),
        ] {
            pending_update(&store, target);
            settings.persistent_incognito = private;
            assert!(Session::read(&store, &settings, selected, Source::Web, restore).is_none());
            settings.persistent_incognito = false;
            assert!(Session::read(&store, &settings, accounts, Source::Web, true).is_none());
        }
    }

    #[test]
    fn startup_keeps_the_saved_position_only_for_the_same_session_and_reader() {
        let store = Snapshots::stale();
        let mut settings = Settings::default();
        settings.navigation.resume_session = true;
        let mut accounts = [Identity::Guest; Purpose::ALL.len()];
        let mut session = Session::new(Page::Home(HomeTab::Popular));
        session.offset = -384.;
        session.home = Some((Source::Web, RankCategory::All, CardPage { cards: vec![], next: Some(7) }));
        snapshot(&accounts).write(&store, &Stored { accounts, session });
        let restored = Session::read(&store, &settings, accounts, Source::Web, true).unwrap();
        assert_eq!(restored.page(), Page::Home(HomeTab::Popular));
        assert_eq!(restored.offset, -384.);
        assert_eq!(restored.home.unwrap().2.next, Some(7));

        let uid = NonZeroU64::MIN;
        accounts[Purpose::Recommendations.index()] = Identity::Saved(uid);
        settings.navigation.home_start = Some(HomeTab::Popular);
        let head = snapshots::home_feed(None);
        head.for_reader(None)
            .write(&store, &CardPage { cards: vec![], next: Some(2) });
        head.for_reader(Some(uid))
            .write(&store, &CardPage { cards: vec![], next: Some(3) });
        let restored = Session::read(&store, &settings, accounts, Source::Web, true).unwrap();
        assert_eq!(restored.page(), Page::Home(HomeTab::Popular));
        assert_eq!(restored.offset, 0.);
        assert_eq!(restored.home.unwrap().2.next, Some(3));
        settings.persistent_incognito = true;
        assert!(Session::read(&store, &settings, accounts, Source::Web, true).is_none());
    }

    #[test]
    fn only_an_explicit_session_restores_recommendations_on_startup() {
        let store = Snapshots::default();
        let mut settings = Settings::default();
        let accounts = [Identity::Guest; Purpose::ALL.len()];
        let mut session = Session::new(Page::Home(HomeTab::Recommend));
        session.offset = -240.;
        session.home = Some((Source::Web, RankCategory::All, CardPage { cards: vec![], next: Some(8) }));
        snapshot(&accounts).write(&store, &Stored { accounts, session });
        snapshots::home_feed(Some(Source::Web))
            .write(&store, &CardPage { cards: vec![], next: Some(2) });

        let startup = Session::read(&store, &settings, accounts, Source::Web, true).unwrap();
        assert!(startup.home.is_none());
        settings.navigation.resume_session = true;
        let restored = Session::read(&store, &settings, accounts, Source::Web, true).unwrap();
        assert_eq!(restored.offset, -240.);
        assert_eq!(restored.home.unwrap().2.next, Some(8));
    }

    #[test]
    fn restored_home_tab_precedes_the_preference_until_it_is_hidden() {
        let store = Snapshots::default();
        let accounts = [Identity::Guest; Purpose::ALL.len()];
        let mut settings = Settings::default();
        settings.navigation.home_start = Some(HomeTab::Ranking);
        let session = Session::new(Page::Home(HomeTab::Popular));
        snapshot(&accounts).write(&store, &Stored { accounts, session });
        let page = |settings: &Settings| {
            Session::read(&store, settings, accounts, Source::Web, true)
                .unwrap()
                .page()
        };
        assert_eq!(page(&settings), Page::Home(HomeTab::Ranking));
        settings.navigation.resume_session = true;
        assert_eq!(page(&settings), Page::Home(HomeTab::Popular));
        settings.navigation.toggle_home_tab(HomeTab::Popular);
        assert_eq!(page(&settings), Page::Home(HomeTab::Ranking));
    }

    #[test]
    fn fixed_startup_and_changed_source_never_restore_an_old_feed() {
        let store = Snapshots::default();
        let mut settings = Settings::default();
        let accounts = [Identity::Guest; Purpose::ALL.len()];
        settings.navigation.resume_session = true;
        let mut session = Session::new(Page::Home(HomeTab::Recommend));
        session.offset = -100.;
        session.home = Some((Source::App, RankCategory::All, CardPage { cards: vec![], next: Some(8) }));
        snapshot(&accounts).write(&store, &Stored { accounts, session });
        let restored = Session::read(&store, &settings, accounts, Source::Web, true).unwrap();
        assert_eq!(restored.offset, 0.);
        assert!(restored.home.is_none());

        settings.navigation.resume_session = false;
        settings.navigation.startup = Destination::Dynamics;
        assert!(Session::read(&store, &settings, accounts, Source::App, true).is_none());
    }
}
