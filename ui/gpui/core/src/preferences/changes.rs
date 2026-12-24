use app_core::history::SearchHint;
use gpui_kit::Global;

#[derive(Clone, Copy)]
pub struct DataRestored {
    pub settings: bool,
    pub accounts: bool,
}

impl Global for DataRestored {}

pub struct SearchSettingsChanged(Option<SearchHint>);

impl Global for SearchSettingsChanged {}

impl SearchSettingsChanged {
    pub fn new(hint: Option<SearchHint>) -> Self {
        Self(hint)
    }

    pub fn affects_browse_hints(&self) -> bool {
        self.0.is_some_and(|hint| hint != SearchHint::Suggestions)
    }
}
