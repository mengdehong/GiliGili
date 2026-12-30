use ui_core::time::FrameInstant as Instant;

use gpui_kit::{
    App, ClickEvent, Context, Entity, EntityId, Pixels, Subscription, Window,
    component::scroll::ScrollbarHandle, px,
};

use super::{Destination, FavoritesOwner, Route};
use crate::{MainView, PageContent};

pub(super) struct PageScroll<'a> {
    pub handle: &'a dyn ScrollbarHandle,
    owner: Option<EntityId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Reselect {
    Top { can_refresh: bool },
    DoubleClickRefresh,
    Loading,
    Idle,
}

impl Reselect {
    fn for_page(offset: Pixels, refreshing: bool, can_refresh: bool) -> Self {
        if offset < Pixels::ZERO {
            Self::Top { can_refresh: can_refresh && !refreshing }
        } else if refreshing {
            Self::Loading
        } else if can_refresh {
            Self::DoubleClickRefresh
        } else {
            Self::Idle
        }
    }

    fn refresh_on_click(self, click_count: usize) -> bool {
        click_count == 2 && matches!(self, Self::DoubleClickRefresh | Self::Top { can_refresh: true })
    }

    pub(super) fn label(self) -> Option<&'static str> {
        match self {
            Self::Top { can_refresh: true } => Some("单击回到顶部，双击刷新"),
            Self::Top { can_refresh: false } => Some("回到顶部"),
            Self::DoubleClickRefresh => Some("双击刷新"),
            Self::Loading => Some("正在刷新"),
            Self::Idle => None,
        }
    }
}

impl MainView {
    pub(crate) fn observe_page_refresh(&mut self, cx: &mut Context<Self>) {
        fn observe<T: 'static>(
            parent: &MainView,
            target: &Entity<T>,
            current: Option<(EntityId, Subscription)>,
            cx: &mut Context<MainView>,
        ) -> Option<(EntityId, Subscription)> {
            let id = target.entity_id();
            if current.as_ref().is_some_and(|(previous, _)| *previous == id) {
                return current;
            }
            let status = |view: &MainView, cx: &App| {
                let top = view
                    .page_scroll(cx)
                    .is_none_or(|scroll| scroll.handle.offset().y >= Pixels::ZERO);
                (top, view.page_refreshing(cx), view.page_can_refresh(cx))
            };
            let mut action = status(parent, cx);
            let subscription = cx.observe(target, move |view, _, cx| {
                let next = status(view, cx);
                if action != next {
                    action = next;
                    cx.notify();
                }
            });
            Some((id, subscription))
        }
        let current = self.refresh_observer.take();
        self.refresh_observer = match self.history.current() {
            Route::List(_, page) => match &page.content {
                PageContent::Search { view, .. } => observe(self, view, current, cx),
                PageContent::Messages { view, .. } => observe(self, view, current, cx),
                PageContent::Library { view, .. } => observe(self, view, current, cx),
                PageContent::Favorites { view, .. } => observe(self, view, current, cx),
                _ => None,
            },
            Route::Favorites { view, .. } => observe(self, view, current, cx),
            Route::Detail { view, .. } => observe(self, view, current, cx),
            Route::Live { view, .. } => observe(self, view, current, cx),
            Route::PgcReviews(view) => observe(self, view, current, cx),
            _ => None,
        };
    }

    pub(super) fn page_scroll<'a>(&'a self, cx: &'a App) -> Option<PageScroll<'a>> {
        let child = |owner, handle| PageScroll { handle, owner: Some(owner) };
        Some(match self.history.current() {
            Route::List(_, state) => match &state.content {
                PageContent::Library { view, .. } => {
                    child(view.entity_id(), view.read(cx).content_scroll())
                }
                PageContent::Favorites { view, .. } => {
                    child(view.entity_id(), view.read(cx).content_scroll())
                }
                PageContent::Messages { view, .. } => {
                    child(view.entity_id(), view.read(cx).navigation_state().0)
                }
                PageContent::Search { view, .. } => {
                    child(view.entity_id(), view.read(cx).results_scroll()?)
                }
                PageContent::Settings(visit) => {
                    child(self.settings_panel.view()?.entity_id(), visit.content_scroll())
                }
                PageContent::MineAccount(_) => {
                    if let Some(view) = self.mine_profile() {
                        child(view.entity_id(), view.read(cx).content_scroll()?)
                    } else {
                        let view = self.mine_connections()?;
                        child(view.entity_id(), view.read(cx).connections_scroll()?)
                    }
                }
                PageContent::Plain => return None,
                _ => PageScroll { handle: &state.scroll, owner: None },
            },
            Route::Dynamics { view, .. } => child(view.entity_id(), view.read(cx).feed_scroll()?),
            Route::Favorites { view, .. } => child(view.entity_id(), view.read(cx).content_scroll()),
            _ => return None,
        })
    }

    pub(super) fn reselect_action(&self, destination: Destination, cx: &App) -> Option<Reselect> {
        if destination == Destination::Search {
            return None;
        }
        match self.history.current() {
            Route::List(page, _) if page.destination() == destination => {}
            Route::Favorites { owner: Some(FavoritesOwner::Mine(_)), .. }
                if destination == Destination::Me => {}
            Route::Favorites { owner: Some(FavoritesOwner::Section), .. }
                if destination == Destination::Favorites => {}
            Route::Dynamics { view, .. }
                if destination == Destination::Dynamics && view.read(cx).feed_tab().is_some() => {}
            _ => return None,
        }
        let scroll = self.page_scroll(cx);
        Some(Reselect::for_page(
            scroll.as_ref().map_or(Pixels::ZERO, |scroll| scroll.handle.offset().y),
            self.page_refreshing(cx),
            scroll.is_some() && self.page_can_refresh(cx),
        ))
    }

    pub(super) fn navigate_sidebar(
        &mut self,
        destination: Destination,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let click_count = event.click_count();
        match self.reselect_action(destination, cx) {
            None => self.navigate(destination, window, cx),
            Some(action) if action.refresh_on_click(click_count) => {
                self.sidebar.replay = Some((destination, cx.background_executor().now()));
                self.refresh_page(window, cx);
            }
            Some(Reselect::Top { .. }) if click_count == 1 => self.return_to_top(window, cx),
            Some(_) => {}
        }
    }

    pub(crate) fn return_to_top(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scroll) = self.page_scroll(cx) else {
            return;
        };
        let y = scroll.handle.offset().y;
        if let Some(page) = self.current_page() {
            page.chrome_hidden.set(false);
        }
        self.advance_to_top(cx.background_executor().now(), y, y, window, cx);
    }

    fn advance_to_top(
        &self,
        start: Instant,
        from: Pixels,
        previous: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scroll) = self.page_scroll(cx) else {
            return;
        };
        let mut offset = scroll.handle.offset();
        if (offset.y - previous).abs() > px(1.) {
            return;
        }
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(start)
            .as_secs_f32();
        let progress = (elapsed / 0.24).min(1.);
        offset.y = if cx.reduce_motion() {
            Pixels::ZERO
        } else {
            from * (1. - progress).powi(3)
        };
        let owner = scroll.owner;
        scroll.handle.set_offset(offset);
        if let Some(owner) = owner {
            App::notify(cx, owner);
        }
        cx.notify();
        if offset.y < Pixels::ZERO {
            let visit = self.history.current_visit_id();
            cx.on_next_frame(window, move |view, window, cx| {
                if view.history.current_visit_id() == visit {
                    view.advance_to_top(start, from, offset.y, window, cx);
                }
            });
        }
    }
}

#[test]
fn only_a_double_click_refreshes_even_during_the_return_to_top_animation() {
    for offset in [px(-30.), px(0.)] {
        let action = Reselect::for_page(offset, false, true);
        assert!(!action.refresh_on_click(1));
        assert!(action.refresh_on_click(2));
        assert!(!action.refresh_on_click(3));
        assert!(!Reselect::for_page(offset, true, true).refresh_on_click(2));
        assert!(!Reselect::for_page(offset, false, false).refresh_on_click(2));
    }
    assert!(matches!(Reselect::for_page(px(-30.), true, true), Reselect::Top { .. }));
    assert_eq!(Reselect::for_page(px(0.), true, true), Reselect::Loading);
    assert_eq!(Reselect::for_page(px(0.), false, false), Reselect::Idle);
}
