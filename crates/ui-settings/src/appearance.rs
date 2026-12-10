use gpui_kit::{
    AnyElement, App, Context, Div, IntoElement, Rems, SharedString, Window,
    component::searchable_list::SearchableListItem, div, prelude::*, relative, rems, rgb,
};

use crate::{
    SettingsView,
    preferences::{DarkTheme, LightTheme},
    ui::Palette,
};

use ui_kit::ui::settings::SettingsChoice;

pub(super) const MODE_LABEL: &str = "外观模式";
pub(super) const LIGHT_LABEL: &str = "浅色主题";
pub(super) const DARK_LABEL: &str = "深色主题";
const SELECT_WIDTH: Rems = rems(200. / 14.);

pub(super) fn matches_theme(title: &str, query: &str) -> bool {
    let matches = |label: &str| label.to_lowercase().contains(query);
    let palette = matches("主题配色");
    let light = || {
        palette
            || [LIGHT_LABEL]
                .into_iter()
                .chain(LightTheme::ALL.map(LightTheme::label))
                .any(matches)
    };
    let dark = || {
        palette
            || [DARK_LABEL]
                .into_iter()
                .chain(DarkTheme::ALL.map(DarkTheme::label))
                .any(matches)
    };
    match title {
        MODE_LABEL => light() || dark(),
        LIGHT_LABEL => light(),
        DARK_LABEL => dark(),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ThemeOption<T> {
    preset: T,
    label: &'static str,
    palette: Palette,
}

impl<T> ThemeOption<T> {
    fn content(&self) -> Div {
        let swatch = div()
            .size(rems(12. / 14.))
            .flex_none()
            .border_1()
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.background))
            .child(div().w(relative(0.5)).h_full().bg(rgb(self.palette.accent)));
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_size(rems(12. / 14.))
            .child(swatch)
            .child(div().min_w_0().truncate().child(self.label))
    }
}

impl<T: Clone + Eq + 'static> SearchableListItem for ThemeOption<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.label.into()
    }

    fn value(&self) -> &T {
        &self.preset
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.content().into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.content()
    }
}

impl SettingsView {
    pub(super) fn light_theme_control(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = self.settings.theme.light();
        SettingsChoice::new(
            "light-theme",
            LIGHT_LABEL,
            LightTheme::ALL.map(|preset| ThemeOption {
                preset,
                label: preset.label(),
                palette: Palette::for_light(preset),
            }),
            (selected, selected.label()),
            |view: &mut SettingsView, preset, window, cx| {
                view.edit_settings(window, cx, |settings| settings.theme.set_light(preset));
            },
            cx,
        )
        .dropdown(SELECT_WIDTH)
    }

    pub(super) fn dark_theme_control(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = self.settings.theme.dark();
        SettingsChoice::new(
            "dark-theme",
            DARK_LABEL,
            DarkTheme::ALL.map(|preset| ThemeOption {
                preset,
                label: preset.label(),
                palette: Palette::for_dark(preset),
            }),
            (selected, selected.label()),
            |view: &mut SettingsView, preset, window, cx| {
                view.edit_settings(window, cx, |settings| settings.theme.set_dark(preset));
            },
            cx,
        )
        .dropdown(SELECT_WIDTH)
    }
}
