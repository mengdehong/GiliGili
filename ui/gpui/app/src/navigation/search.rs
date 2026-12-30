use gpui_kit::{
    Context, Div, Entity, FocusHandle, Subscription, Window,
    base::{Presence, Transition},
    div,
    prelude::*,
    px, rgb,
};
use ui_core::playback::Departure;
use ui_search::{PromptEvent, SearchPrompt};

use super::{Destination, Page, Route};
use crate::{MainView, PageContent, Palette, ui};

pub(crate) struct SearchBar {
    pub(crate) prompt: Entity<SearchPrompt>,
    restore: Option<FocusHandle>,
    _events: Subscription,
}

impl SearchBar {
    fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let prompt = cx.new(|cx| SearchPrompt::new(window, cx));
        let events = cx.subscribe_in(&prompt, window, |view, prompt, event, window, cx| {
            if view.search_bar.as_ref().is_none_or(|bar| &bar.prompt != prompt) {
                return;
            }
            match event {
                PromptEvent::Edit => view.open_search(window, cx),
                PromptEvent::Dismiss => {
                    view.close_search(window, cx);
                }
                PromptEvent::Search(text) => view.search_text(text, window, cx),
                PromptEvent::Link(target) => {
                    view.close_search(window, cx);
                    view.open_link_target(target, window, cx);
                }
            }
        });
        Self { prompt, restore: None, _events: events }
    }
}

impl MainView {
    pub(crate) fn active_prompt(&self) -> Option<&Entity<SearchPrompt>> {
        let bar = self.search_bar.as_ref()?;
        bar.restore.as_ref().map(|_| &bar.prompt)
    }

    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_prompt().is_none() {
            self.cancel_pending_link(cx);
            self.cancel_history_swipe(cx);
            self.stop_card_previews(Some(window), cx);
            let focus = if self.current_search().is_some() {
                self.page_focus().clone()
            } else {
                window.focused(cx).unwrap_or_else(|| self.page_focus().clone())
            };
            let bar = self.search_bar.get_or_insert_with(|| SearchBar::new(window, cx));
            bar.restore = Some(focus);
        }
        if let Some(prompt) = self.active_prompt() {
            prompt.update(cx, |prompt, cx| prompt.begin(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn sync_search_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = self.current_search() else {
            self.search_bar = None;
            return;
        };
        let keyword = results.read(cx).keyword().unwrap_or_default().to_owned();
        let bar = self.search_bar.get_or_insert_with(|| SearchBar::new(window, cx));
        bar.prompt.update(cx, |prompt, cx| prompt.end(&keyword, window, cx));
    }

    pub(crate) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(focus) = self.search_bar.as_mut().and_then(|bar| bar.restore.take()) else {
            return false;
        };
        self.sync_search_bar(window, cx);
        window.focus(&focus, cx);
        cx.notify();
        true
    }

    pub(crate) fn escape_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(prompt) = self.active_prompt() else {
            return false;
        };
        prompt.update(cx, |prompt, cx| prompt.escape(window, cx)) || self.close_search(window, cx)
    }

    pub(crate) fn search_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.trim();
        if text.is_empty() {
            self.open_search(window, cx);
            return;
        }
        self.close_search(window, cx);
        let previous = self.current_search().cloned();
        if let Some(view) = &previous
            && view.read(cx).keyword() == Some(text)
        {
            view.update(cx, |search, cx| search.search_text(text, window, cx));
            return;
        }
        let page = Page::Section(Destination::Search);
        let departure = Departure::to_page(page, self.settings.media.home_mini_player);
        self.push_route(departure, window, cx, |main, window, cx| {
            let route = Self::list_route(
                page,
                &main.settings,
                main.home_feeds.recommendation_source(&main.settings.feed),
                &main.account_view,
                window,
                cx,
            );
            if let Route::List(_, state) = &route
                && let PageContent::Search { view, .. } = &state.content
            {
                if let Some(previous) = previous {
                    previous.update(cx, |prior, cx| {
                        view.update(cx, |search, cx| search.inherit_filters(prior, window, cx));
                    });
                }
                view.update(cx, |search, cx| search.search_text(text, window, cx));
            }
            (route, None)
        });
    }

    pub(crate) fn search_layer(
        &self,
        width: f32,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let prompt = self.active_prompt()?;
        let progress = Presence::new("search-panel", true)
            .transition(Transition::new(ui::motion::DIALOG))
            .sample(window, cx)
            .progress;
        prompt.update(cx, |prompt, cx| prompt.set_layout(width, palette, progress, cx));
        Some(
            div()
                .absolute()
                .inset_0()
                .top(px(self.toolbar_height() - 1.))
                .overflow_hidden()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .top(px(1.))
                        .occlude()
                        .bg(rgb(0x000000).opacity(0.18 * progress))
                        .on_any_mouse_down(cx.listener(|view, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            view.close_search(window, cx);
                        })),
                )
                .child(div().w(px(width)).occlude().child(prompt.clone())),
        )
    }
}
