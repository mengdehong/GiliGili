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
        if menu == Menu::Time && self.close_time_action() {
            self.reveal();
        } else if self.shell.family == UiFamily::LargeScreen && menu == Menu::Audio {
            self.show_menu_at(Menu::Video, Some(self.triggers.parent.get()));
        } else if self.shell.family == UiFamily::LargeScreen
            && matches!(menu,Menu::Caption(c) if c!=captions::Panel::Tracks)
        {
            self.show_menu_at(
                Menu::Caption(captions::Panel::Tracks),
                Some(self.triggers.parent.get()),
            );
        } else if menu == Menu::Order {
            self.show_menu_at(Menu::End, Some(self.end_labels().len().saturating_sub(1)));
        } else if let Menu::Comments(Some(c)) = menu {
            self.show_menu_at(
                Menu::Comments(None),
                Control::ALL.iter().position(|other| *other == c),
            );
        } else if self.more_parent.get().is_some() {
            self.triggers.pin();
            self.open_more_tools();
        } else {
            self.triggers.pin();
            self.menu.set(None);
            self.reveal();
        }
    }

    pub(super) fn choose_comment(self, control: Option<Control>, index: usize) {
        let mut settings = self.danmaku.get_untracked();
        let was_on = settings.enabled();
        let avoiding = settings.avoid_subjects();
        if let Some(c) = control {
            c.apply(&mut settings, index);
        } else if let Some(c) = Control::ALL.get(index) {
            self.item.set(index);
            if !c.toggle() {
                self.show_menu(Menu::Comments(Some(*c)));
                return;
            }
            let next = 1 - c.selected(&settings);
            c.apply(&mut settings, next);
        } else if index == Control::ALL.len() {
            settings = self.shell.preferences.get_untracked().danmaku;
            self.item.set(index);
        } else {
            return;
        }
        let enabled = settings.enabled();
        let changed_mask = settings.avoid_subjects() != avoiding;
        self.danmaku.set(settings);
        if enabled != was_on {
            self.comments_changed();
        } else if enabled {
            if changed_mask {
                self.check_subjects(self.position());
                if index < Control::ALL.len() {
                    return;
                }
            }
            // The cached window includes unfiltered candidates. Do not
            // interrupt an outstanding segment download to change a style.
            self.draw_layers(self.position());
        }
        if control.is_some() {
            self.menu_back(Menu::Comments(control));
        }
    }
}
