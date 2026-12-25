use app_core::history::SearchHint;
use gpui_kit::{Context, Subscription, App, prelude::*};
use ui_core::{
    preferences::changes::{DataRestored, SearchSettingsChanged},
    services::DataWork,
};
use crate::{Card, LocalHistory, SettingsView, Form, Row, Control};

const HISTORY: &str = "记录搜索历史";
const MODULES: &str = "搜索页显示";

fn label(hint: SearchHint) -> &'static str {
    match hint {
        SearchHint::Suggestions => "搜索联想",
        SearchHint::Hot => "热搜",
        SearchHint::Discovery => "搜索发现",
        SearchHint::Default => "默认词",
    }
}

struct Saved {
    recording: bool,
    modules: Vec<(SearchHint, bool)>,
    blocked: usize,
}

impl Saved {
    fn read(cx: &App) -> Result<Self, String> {
        let store = cx.global::<LocalHistory>().store()?;
        let mut modules = Vec::new();
        for module in SearchHint::ALL {
            modules.push((module, store.search_hint_visible(module).map_err(|e| e.to_string())?));
        }
        Ok(Self {
            recording: store.search_recording_enabled().map_err(|e| e.to_string())?,
            modules,
            blocked: store.search_blocked_users().map_err(|e| e.to_string())?.len(),
        })
    }
}

pub(crate) struct SearchSettings {
    saved: Result<Saved, String>,
    error: Option<(&'static str, String)>,
    _changes: Subscription,
    _restored: Subscription,
}

impl SearchSettings {
    pub(crate) fn new(cx: &mut Context<SettingsView>) -> Self {
        Self {
            saved: Saved::read(cx),
            error: None,
            _changes: cx.observe_global::<SearchSettingsChanged>(SettingsView::refresh_search_settings),
            _restored: cx.observe_global::<DataRestored>(SettingsView::refresh_search_settings),
        }
    }

    pub(super) fn blacklist_summary(&self) -> String {
        match &self.saved {
            Ok(saved) if saved.blocked == 0 => "平台与本地黑名单".into(),
            Ok(saved) => format!("仅在搜索中屏蔽 {} 人", saved.blocked),
            Err(_) => "搜索名单读取失败".into(),
        }
    }
}

impl SettingsView {
    fn refresh_search_settings(&mut self, cx: &mut Context<Self>) {
        self.search_settings.saved = Saved::read(cx);
        cx.notify();
    }

    fn set_search_option(&mut self, module: Option<SearchHint>, enabled: bool, cx: &mut Context<Self>) {
        let result = cx.global::<LocalHistory>().store().and_then(|store| {
            match module {
                Some(hint) => store.set_search_hint_visible(hint, enabled),
                None => store.set_search_recording_enabled(enabled),
            }
            .map_err(|e| e.to_string())
        });
        self.search_settings.error = match result {
            Ok(()) => {
                cx.set_global(SearchSettingsChanged::new(module));
                None
            }
            Err(error) => {
                crate::local_data(cx).record_error("无法更新搜索选项", &error);
                Some((
                    if module.is_some() { MODULES } else { HISTORY },
                    format!("无法更新搜索选项。{error}"),
                ))
            }
        };
        cx.notify();
    }

    pub(super) fn search_setting_rows(
        &self,
        form: &mut Form,
        matches: impl Fn(Card, &str) -> bool,
        cx: &Context<Self>,
    ) {
        let card = Card::Recommendations;
        let history = matches(card, HISTORY);
        let modules = matches(card, MODULES)
            || matches(card, "默认搜索词")
            || SearchHint::ALL.into_iter().any(|hint| matches(card, label(hint)));
        if !history && !modules {
            return;
        }
        let settings = &self.search_settings;
        let saved = match &settings.saved {
            Ok(saved) => saved,
            Err(error) => {
                let mut row = Row::new("搜索", Control::Actions(Vec::new()));
                row.status = Some(format!("无法读取本地搜索设置。{error}"));
                row.enabled = false;
                form.bind(row, cx, |_, _, _, _| {});
                return;
            }
        };
        let row = |title, control| {
            let mut row = Row::new(title, control);
            row.enabled = !DataWork::busy(cx);
            row.status = settings
                .error
                .as_ref()
                .and_then(|(key, error)| (*key == title).then(|| error.clone()));
            row
        };
        if history {
            form.bind(row(HISTORY, Control::Toggle(saved.recording)), cx, |view, i, _, cx| {
                view.set_search_option(None, i != 0, cx)
            });
        }
        if modules {
            let checks = saved.modules.iter().map(|&(module, on)| (label(module), on)).collect();
            form.bind(row(MODULES, Control::Checks(checks)), cx, |view, i, _, cx| {
                if let Ok(saved) = &view.search_settings.saved
                    && let Some(&(module, enabled)) = saved.modules.get(i)
                {
                    view.set_search_option(Some(module), !enabled, cx);
                }
            });
        }
    }
}
