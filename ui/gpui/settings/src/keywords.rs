use gpui_kit::{
    Context, Div, ElementId,
    component::{Disableable, button::Button},
};
use ui_core::services::DataWork;
use crate::{
    SettingsView,
    preferences::{Settings, append_keywords},
    host::{self, Draft},
};
use ui_nsh_widgets::settings::{Editor, FieldKind, Edit};

pub(super) fn keyword_chip(id: impl Into<ElementId>, word: &str, disabled: bool) -> Button {
    crate::controls::removable_chip(id, word, format!("移除关键词 {word}")).disabled(disabled)
}

pub(crate) struct PreferenceKeywords {
    draft: Draft,
    preference: fn(&mut Settings) -> &mut Vec<String>,
}
impl PreferenceKeywords {
    pub fn new(preference: fn(&mut Settings) -> &mut Vec<String>) -> Self {
        Self { draft: Draft::default(), preference }
    }
    pub fn clear(&mut self) {
        self.draft = Draft::default();
    }
    pub fn render(
        &self,
        title: &'static str,
        help: &'static str,
        saved: &[String],
        cx: &Context<SettingsView>,
    ) -> Div {
        let editor = Editor {
            title,
            help,
            placeholder: "输入关键词，回车添加",
            enabled: !DataWork::busy(cx),
            kind: FieldKind::Keywords(saved.to_vec()),
            error: None,
        };
        let preference = self.preference;
        let draft = self.draft.clone();
        host::editor(editor, &self.draft, cx, move |view, edit, window, cx| {
            if DataWork::busy(cx) {
                return;
            }
            match edit {
                Edit::Remove(word) => {
                    view.edit_settings(window, cx, |s| preference(s).retain(|w| w != &word))
                }
                Edit::Submit(text) => {
                    view.edit_settings(window, cx, |s| append_keywords(preference(s), &text));
                    if view.settings_error.is_none() {
                        draft.clear_submitted(&text);
                    }
                }
            }
        })
    }
}
