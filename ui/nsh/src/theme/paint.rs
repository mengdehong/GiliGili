use mobile_client::preferences::{Preferences, appearance::AppearanceMode};
use nsh_core::prelude::*;
use ui_model::design::theme::Palette;

use ui_nsh_widgets::tokens::{UiPalette, provide_palette};

pub(crate) fn install(preferences: Signal<Preferences>) {
    let settings = computed(move || preferences.with(|p| p.appearance));
    let mode = computed(move || settings.get().mode);
    effect(move || {
        set_color_scheme(match mode.get() {
            AppearanceMode::Light => Appearance::Light,
            AppearanceMode::Dark => Appearance::Dark,
            AppearanceMode::System => Appearance::System,
        });
    });
    let scale = computed(move || settings.get().font_scale);
    effect(move || set_font_scale(scale.get().map(|value| f32::from(value) / 100.)));
    let palette = computed(move || {
        preferences.with(|p| {
            let a = p.appearance;
            (a.mode, a.light, a.dark, a.accent, a.active_seed(p.visuals))
        })
    });
    let colors = computed(move || {
        let (mode, light, night, accent, seed) = palette.get();
        let dark = match mode {
            AppearanceMode::System => dark(),
            AppearanceMode::Light => false,
            AppearanceMode::Dark => true,
        };
        match seed {
            Some(seed) => Palette::generated(seed, dark),
            None => Palette::new(light, night, accent, dark),
        }
    });
    provide_palette(computed(move || {
        let mut palette = widget_palette(colors.get());
        if let Some(effect) = super::local::backdrop() {
            palette.surface = palette.surface.opacity(f32::from(effect.surface) / 100.);
            palette.chrome = palette.chrome.opacity(f32::from(effect.chrome) / 100.);
        }
        palette
    }));
}

fn widget_palette(p: Palette) -> UiPalette {
    UiPalette {
        background: rgb(p.base.background),
        chrome: rgb(p.base.chrome),
        popover: rgb(p.base.popover),
        surface: rgb(p.base.surface),
        input: rgb(p.base.input),
        ink: rgb(p.base.ink),
        muted: rgb(p.base.muted),
        meta: rgb(p.base.meta),
        border: rgb(p.base.border),
        hover: rgb(p.base.hover),
        pressed: rgb(p.base.pressed),
        accent: rgb(p.accent.fill),
        player_accent: rgb(p.player_accent),
        accent_hover: rgb(p.accent.hover),
        accent_active: rgb(p.accent.active),
        selection: rgb(p.accent.selection),
        on_accent: rgb(p.on_accent),
        divider: rgb(p.divider),
        danger: rgb(p.status.danger.ink),
        danger_tint: rgb(p.status.danger.tint),
        warning: rgb(p.status.warning.ink),
        warning_tint: rgb(p.status.warning.tint),
        info_tint: rgb(p.status.info.tint),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_fallback_matches_default_dark_theme() {
        let settings = mobile_client::preferences::appearance::Appearance::default();
        assert_eq!(
            UiPalette::default(),
            widget_palette(Palette::new(
                settings.light,
                settings.dark,
                settings.accent,
                true
            ))
        );
    }
}
