use super::*;
use ui_model::shortcuts::Shortcut;

impl Browser {
    pub(super) fn listen_for_shortcuts(self) {
        on_host_event("giligili.shortcut", move |e| {
            if self.detail.current.get_untracked().is_some()
                || self.gallery.visible()
                || self.search.get_untracked()
                || self.history.editing.get_untracked()
                || untracked(|| self.history.confirming() || lifecycle() == Lifecycle::Background)
            {
                return;
            }
            self.confirm.cancel();
            if e.as_str() == Some("alt-right")
                && self.shell.family == UiFamily::LargeScreen
                && self.sheet.get_untracked().is_none()
            {
                self.shell.note_key_input();
                self.travel(true);
                return;
            }
            let Some(action) = e.as_str().and_then(|key| {
                self.shell
                    .preferences
                    .with_untracked(|p| p.shortcuts.resolve_app(key))
            }) else {
                return;
            };
            if let Some(sheet) = self.sheet.get_untracked() {
                if sheet == Sheet::Shortcuts && action == Shortcut::Help {
                    self.sheet.set(None);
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
