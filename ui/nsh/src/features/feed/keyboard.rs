use super::*;
use ui_model::shortcuts::Shortcut;

impl Browser {
    pub(super) fn listen_for_shortcuts(self) {
        on_host_event("giligili.shortcut", move |e| {
            if self.detail.is_open_untracked()
                || self.gallery.visible()
                || self.search.get_untracked()
                || self.history.editing.get_untracked()
                || untracked(|| self.history.confirming() || lifecycle() == Lifecycle::Background)
            {
                return;
            }
            self.confirm.cancel();
            let Some(key) = e.as_str() else {
                return;
            };
            if key == "alt-right"
                && self.shell.family == UiFamily::LargeScreen
                && self.sheet.get_untracked().is_none()
            {
                self.shell.note_key_input();
                self.travel(true);
                return;
            }
            let Some(action) = self
                .shell
                .preferences
                .with_untracked(|p| p.shortcuts.resolve_app(key))
            else {
                return;
            };
            if let Some(sheet) = self.sheet.get_untracked() {
                if sheet == Sheet::Shortcuts && action == Shortcut::Help {
                    self.sheet.set(None);
                }
                return;
            }
            if action == Shortcut::ToggleSidebar {
                if self.shell.policy_untracked().is_tablet() {
                    self.shell.sidebars.toggle_navigation(self.shell);
                }
                return;
            }
            self.shell.note_key_input();
            match action {
                Shortcut::Search => self.key("search"),
                Shortcut::OpenLink => self.search.set(true),
                Shortcut::Help => self.sheet.set(Some(Sheet::Shortcuts)),
                Shortcut::RefreshPage => self.select_tool(REFRESH_TOOL),
                Shortcut::PlayerSettings => self.sheet.set(Some(Sheet::Settings)),
                _ => {
                    if let Some(index) = action.primary_index()
                        && let Some(item) = self
                            .chrome
                            .with_untracked(|nav| nav.primary.get(index).copied())
                    {
                        self.select_rail(item);
                    }
                }
            }
        });
    }
}
