use std::rc::Rc;

use app_core::feed::Source;
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render, ScrollHandle,
    Subscription, Window,
    base::input::{InputEvent, InputState},
    div,
    prelude::*,
};
use ui_account::AccountView;
use ui_core::{
    accounts::AccountChanges, incognito::Incognito, playback::CdnSample,
    preferences::changes::DataRestored,
};
use ui_kit::ui::{Palette, page::content_width};

use crate::{
    CurrentSettings, DataSettings, FavoritePicker, MessageSettings, Section, Sections, Settings,
    cdn::CdnSettings, danmaku::RuleEditor, feed::FeedSettings, keywords::PreferenceKeywords,
    maintenance::MaintenanceSettings, messages::EditMessagePrefs, search::SearchSettings,
    segments::SegmentSettings, shortcuts::ShortcutEditor, sponsor, updates::AppUpdate,
};

#[cfg(any(target_os = "linux", windows))]
use crate::desktop;

pub enum SettingsEvent {
    SelectSection(Section),
    OpenShortcutSearch,
    SetIncognito(Incognito),
    ChooseRecommendationSource(Option<Source>),
    OpenBlacklist,
}

type SaveSettings = dyn Fn(Settings, &mut Window, &mut App) -> Result<Settings, String>;

pub struct SettingsPersistence {
    save: Box<SaveSettings>,
    pub(crate) publish: fn(Settings, &mut App),
}

impl SettingsPersistence {
    pub fn new(
        save: impl Fn(Settings, &mut Window, &mut App) -> Result<Settings, String> + 'static,
        publish: fn(Settings, &mut App),
    ) -> Self {
        Self { save: Box::new(save), publish }
    }
}

pub struct SettingsVisit {
    pub(crate) input: Entity<InputState>,
    pub(crate) sections: Sections,
    pub(crate) scroll: ScrollHandle,
    _input_events: Subscription,
}

impl SettingsVisit {
    pub fn search_text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn restore_search(&self, text: String, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    }

    pub fn reset_search(&self, window: &mut Window, cx: &mut App) {
        if !self.input.read(cx).value().is_empty() {
            self.input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.scroll.set_offset(Default::default());
    }

    pub fn navigation_focus(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        self.sections.navigation_focus(window, cx)
    }
}

pub(crate) struct ActiveVisit {
    pub(crate) section: Section,
    pub(crate) visit: Rc<SettingsVisit>,
}

pub struct SettingsView {
    focus: FocusHandle,
    pub(crate) active: Option<ActiveVisit>,
    width: f32,
    pub(crate) settings: Settings,
    pub(crate) settings_error: Option<String>,
    pub(crate) persistence: SettingsPersistence,
    pub(crate) account_view: Entity<AccountView>,
    pub(crate) message_settings: Entity<MessageSettings>,
    pub(crate) shortcut_editor: ShortcutEditor,
    pub(crate) data_settings: DataSettings,
    pub(crate) player_rate_input: Entity<InputState>,
    pub(crate) subtitle_fullscreen_preview: bool,
    pub(crate) danmaku_rule_editor: RuleEditor,
    pub(crate) cdn_settings: CdnSettings,
    pub(crate) maintenance: MaintenanceSettings,
    pub(crate) favorite_picker: FavoritePicker,
    pub(crate) comment_keywords: PreferenceKeywords,
    pub(crate) dynamic_keywords: PreferenceKeywords,
    pub(crate) feed_settings: FeedSettings,
    pub(crate) search_settings: SearchSettings,
    pub(crate) segment_settings: SegmentSettings,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(active) = &self.active else {
            return div().into_any_element();
        };
        active.visit.sections.update_layout(
            active.section,
            content_width(self.width, self.settings.scale()),
            window,
            cx,
        );
        let palette = Palette::for_theme(self.settings.theme, window);
        self.settings_page(active, self.width, palette, window, cx)
            .into_any_element()
    }
}

impl SettingsView {
    pub fn new(
        settings_error: Option<String>,
        account_view: Entity<AccountView>,
        persistence: SettingsPersistence,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = cx.global::<CurrentSettings>().0.clone();
        let message_settings = cx.new(|cx| MessageSettings::new(window, cx));
        let subscriptions = vec![
            cx.observe_global::<CurrentSettings>(Self::settings_synced),
            cx.observe_global_in::<DataRestored>(window, Self::data_restored),
            cx.observe_global_in::<AccountChanges>(window, |view, window, cx| {
                view.message_settings
                    .update(cx, |settings, cx| settings.refresh_account(window, cx));
            }),
            cx.observe_global::<AppUpdate>(|_, cx| cx.notify()),
            cx.observe(&sponsor::connection(cx), |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &message_settings,
                window,
                |view, _, event: &EditMessagePrefs, window, cx| {
                    view.edit_settings(window, cx, |settings| settings.messages = event.0);
                },
            ),
            #[cfg(any(target_os = "linux", windows))]
            cx.observe_global::<desktop::VideoAssociation>(|_, cx| cx.notify()),
        ];
        Self {
            focus: cx.focus_handle(),
            active: None,
            width: f32::from(window.viewport_size().width),
            settings_error,
            persistence,
            account_view,
            message_settings,
            shortcut_editor: ShortcutEditor::new(window, cx),
            data_settings: DataSettings::new(&settings.webdav.prefs, window, cx),
            player_rate_input: cx.new(|cx| InputState::new(window, cx).placeholder("如 1.3")),
            subtitle_fullscreen_preview: false,
            danmaku_rule_editor: RuleEditor::new(window, cx),
            cdn_settings: CdnSettings::new(window, cx),
            maintenance: MaintenanceSettings::new(&settings, window, cx),
            favorite_picker: FavoritePicker::default(),
            comment_keywords: PreferenceKeywords::new(
                |settings| &mut settings.comments.keywords,
                window,
                cx,
            ),
            dynamic_keywords: PreferenceKeywords::new(
                |settings| &mut settings.dynamics.keywords,
                window,
                cx,
            ),
            feed_settings: FeedSettings::new(&settings.feed.filters, window, cx),
            search_settings: SearchSettings::new(window, cx),
            segment_settings: SegmentSettings::new(&settings.segments, window, cx),
            settings,
            _subscriptions: subscriptions,
        }
    }

    pub fn new_visit(
        section: Section,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Rc<SettingsVisit> {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索设置"));
        let input_events = cx.subscribe(&input, {
            let scroll = scroll.clone();
            move |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    scroll.set_offset(Default::default());
                    cx.notify();
                }
            }
        });
        Rc::new(SettingsVisit {
            input,
            sections: Sections::new(section, window, cx),
            scroll,
            _input_events: input_events,
        })
    }

    pub fn activate(
        &mut self,
        section: Section,
        visit: Rc<SettingsVisit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(windows)]
        crate::system_switches::refresh_on_entry(section, cx);
        if visit.sections.picker.read(cx).selected_value() != Some(&section) {
            visit.reset_search(window, cx);
            visit
                .sections
                .picker
                .update(cx, |picker, cx| picker.set_selected_value(&section, window, cx));
        }
        self.active = Some(ActiveVisit { section, visit });
        if section == Section::Playback {
            self.recheck_sponsor_server(cx);
        }
        #[cfg(any(target_os = "linux", windows))]
        if desktop::can_register_associations() {
            desktop::VideoAssociation::ensure_loaded(cx);
        }
        cx.notify();
    }

    pub fn deactivate(&mut self) {
        self.active = None;
        self.shortcut_editor.cancel_capture();
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            cx.notify();
        }
    }

    pub fn set_cdn_sample(&mut self, sample: CdnSample) {
        self.cdn_settings.sample(sample);
    }

    pub fn error(&self) -> Option<&str> {
        self.settings_error.as_deref()
    }

    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.settings_error = error;
        cx.notify();
    }

    pub(crate) fn edit_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Settings),
    ) {
        if let Err(error) = self.try_edit_settings(window, cx, edit) {
            self.settings_error = Some(error);
        }
        cx.notify();
    }

    pub(crate) fn try_edit_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Settings),
    ) -> Result<(), String> {
        let mut next = cx.global::<CurrentSettings>().0.clone();
        edit(&mut next);
        self.settings = (self.persistence.save)(next, window, cx)?;
        self.settings_error = None;
        Ok(())
    }

    fn settings_synced(&mut self, cx: &mut Context<Self>) {
        let settings = &cx.global::<CurrentSettings>().0;
        if self.settings.webdav.prefs != settings.webdav.prefs {
            self.data_settings.clear_webdav_check();
        }
        self.danmaku_rule_editor.discard_stale(&settings.danmaku.rules);
        self.settings = settings.clone();
        cx.notify();
    }

    fn data_restored(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restored = *cx.global::<DataRestored>();
        if restored.settings {
            self.settings = cx.global::<CurrentSettings>().0.clone();
            self.settings_error = None;
            self.danmaku_rule_editor = RuleEditor::new(window, cx);
            let settings = &self.settings;
            self.data_settings.sync(&settings.webdav.prefs, window, cx);
            self.maintenance = MaintenanceSettings::new(settings, window, cx);
            self.segment_settings = SegmentSettings::new(&settings.segments, window, cx);
            self.feed_settings = FeedSettings::new(&settings.feed.filters, window, cx);
            self.comment_keywords.clear(window, cx);
            self.dynamic_keywords.clear(window, cx);
        }
        if restored.accounts {
            self.favorite_picker = FavoritePicker::default();
        }
        cx.notify();
    }
}
