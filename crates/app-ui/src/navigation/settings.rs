use gpui_kit::{Context, Entity, Window};
use ui_core::{actions::OpenSettings, navigation::SettingsSection};
use ui_settings::{SettingsEvent, SettingsView};

use super::{Destination, MineTab, Page, Route};
use crate::{MainView, PageContent};

impl MainView {
    pub(crate) fn handle_settings_event(
        &mut self,
        _: &Entity<SettingsView>,
        event: &SettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match *event {
            SettingsEvent::SelectSection(section) => self.select_settings_section(section, window, cx),
            SettingsEvent::OpenShortcutSearch => {
                self.select_settings_section(SettingsSection::Shortcuts, window, cx);
                self.focus_settings_search(window, cx);
            }
            SettingsEvent::SetIncognito(mode) => self.set_incognito(mode, window, cx),
            SettingsEvent::ChooseRecommendationSource(source) => {
                self.choose_recommendation_source(source, window, cx);
            }
            SettingsEvent::OpenBlacklist => self.open_page(Page::Mine(MineTab::Blacklist), window, cx),
        }
    }

    pub(crate) fn open_settings(
        &mut self,
        action: OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            OpenSettings::Page => self.navigate(Destination::Settings, window, cx),
            OpenSettings::Section(section) => {
                if matches!(self.history.current(), Route::List(Page::Settings(_), _)) {
                    self.select_settings_section(section, window, cx);
                } else {
                    self.open_page(Page::Settings(section), window, cx);
                }
            }
        }
    }

    fn select_settings_section(
        &mut self,
        section: SettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Route::List(Page::Settings(current), page) = self.history.current() else {
            return;
        };
        let PageContent::Settings(visit) = &page.content else {
            return;
        };
        visit.reset_search(window, cx);
        if *current == section {
            cx.notify();
            return;
        }
        page.resume_focus.replace(visit.navigation_focus(window, cx));
        self.open_page(Page::Settings(section), window, cx);
    }

    pub(crate) fn focus_settings_search(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.settings_view
            .update(cx, |settings, cx| settings.focus_search(window, cx))
    }
}
