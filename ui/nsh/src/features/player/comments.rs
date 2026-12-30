//! Playback-only adjustments. Global defaults and private word lists are
//! edited in Settings. The checkpoint carries this session's choices.
use super::*;

impl Player {
    pub(super) fn comment_labels() -> Vec<String> {
        Control::ALL
            .into_iter()
            .map(|c| c.label().to_owned())
            .chain(std::iter::once("恢复默认弹幕设置".to_owned()))
            .collect()
    }

    pub(super) fn menu_back(self, menu: Menu) {
        if menu == Menu::Speed && self.triggers.hold_source.get_untracked().is_some() {
            self.switch_speed(false);
            return;
        }
        if menu == Menu::AudioDelay {
            self.flush_audio_delay();
        }
        if menu == Menu::Time && self.close_time_action() {
            self.reveal();
        } else if (self.shell.family != UiFamily::Phone || self.audio_only())
            && matches!(
                menu,
                Menu::Audio | Menu::VideoRoutes | Menu::AudioRoutes | Menu::Translation
            )
        {
            self.show_menu_at(Menu::Video, Some(self.triggers.parent.get()));
        } else if let Menu::Caption(panel) = menu
            && let Some(parent) = panel.parent(self.shell.tv)
        {
            self.show_menu(Menu::Caption(parent));
        } else if menu == Menu::Order {
            self.show_menu_at(Menu::End, Some(self.end_labels().len().saturating_sub(1)));
        } else if let Menu::Comments(Some(c)) = menu {
            self.show_menu_at(
                Menu::Comments(None),
                Control::ALL.iter().position(|other| *other == c),
            );
        } else if let Some(parent) = self.menu_parent_untracked() {
            self.triggers.pin();
            self.open_more_tools_at(Some(parent));
        } else {
            self.triggers.pin();
            self.set_surface(PlayerSurface::None);
            self.reveal();
        }
    }

    pub(super) fn choose_comment(self, control: Option<Control>, index: usize) {
        if let Some(c) = control {
            self.edit_comment(|settings| c.apply(settings, index));
            self.menu_back(Menu::Comments(control));
        } else if let Some(c) = Control::ALL.get(index) {
            self.item.set(index);
            if !c.toggle() {
                self.show_menu(Menu::Comments(Some(*c)));
                return;
            }
            self.edit_comment(|settings| {
                let next = 1 - c.selected(settings);
                c.apply(settings, next);
            });
        } else if index == Control::ALL.len() {
            let defaults = self.shell.preferences.get_untracked().danmaku;
            self.item.set(index);
            self.edit_comment(|settings| *settings = defaults);
        }
    }
}
