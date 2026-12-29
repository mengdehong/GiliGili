use mobile_client::preferences::{Preferences, appearance::AppearanceMode};
use nsh_core::prelude::*;
use ui_model::design::theme::{AccentChoice, DarkTheme, LightTheme, Palette, shade, wallpaper};

use ui_nsh_widgets::tokens::{UiPalette, provide_palette};

pub(crate) const TV_FONT_TIERS: [(&str, u16); 3] = [("标准", 100), ("大", 115), ("超大", 125)];

pub(crate) fn tv_font_tier(scale: Option<u16>) -> usize {
    match scale {
        Some(v) if v >= 120 => 2,
        Some(v) if v >= 108 => 1,
        _ => 0,
    }
}

pub(crate) fn dark_for(mode: AppearanceMode) -> bool {
    match mode {
        AppearanceMode::System => dark(),
        AppearanceMode::Light => false,
        AppearanceMode::Dark => true,
    }
}

pub(crate) fn install(preferences: Signal<Preferences>, tv: bool) {
    let settings = computed(move || preferences.with(|p| p.appearance));
    let mode = computed(move || settings.get().mode);
    effect(move || {
        set_color_scheme(if tv {
            Appearance::Dark
        } else {
            match mode.get() {
                AppearanceMode::Light => Appearance::Light,
                AppearanceMode::Dark => Appearance::Dark,
                AppearanceMode::System => Appearance::System,
            }
        });
    });
    let scale = computed(move || settings.get().font_scale);
    effect(move || {
        let factor = if tv {
            Some(f32::from(TV_FONT_TIERS[tv_font_tier(scale.get())].1) / 100.)
        } else {
            scale.get().map(|value| f32::from(value) / 100.)
        };
        set_font_scale(factor);
    });
    let palette = computed(move || {
        preferences.with(|p| {
            let a = p.appearance;
            (a.mode, a.light, a.dark, a.accent, a.active_seed(p.visuals))
        })
    });
    let colors = computed(move || {
        if tv {
            return widget_palette(
                Palette::new(
                    LightTheme::DEFAULT,
                    DarkTheme::Default,
                    AccentChoice::Theme,
                    true,
                ),
                false,
            );
        }
        let (mode, light, night, accent, seed) = palette.get();
        let dark = dark_for(mode);
        match seed {
            Some(seed) => widget_palette(Palette::generated(seed, dark), true),
            None => widget_palette(Palette::new(light, night, accent, dark), false),
        }
    });
    provide_palette(computed(move || {
        let mut palette = colors.get();
        if !tv && let Some(effect) = super::local::backdrop() {
            let surface_alpha = f32::from(wallpaper::interface_opacity(
                effect.surface,
                palette.is_dark,
            )) / 100.;
            palette.surface = palette.surface.opacity(surface_alpha);
            palette.chrome = palette.chrome.opacity(f32::from(effect.chrome) / 100.);
            palette.segment_trough = palette.ink.opacity(0.15 * surface_alpha);
            palette.segment_thumb = (if palette.is_dark {
                palette.pressed
            } else {
                palette.popover
            })
            .opacity(0.82 * surface_alpha);
        }
        palette
    }));
}

fn widget_palette(p: Palette, generated: bool) -> UiPalette {
    let is_dark = p.divider == 0xffffff;
    let (segment_trough, segment_thumb, segment_thumb_border) = if is_dark {
        (
            rgb(p.base.hover),
            rgb(shade(p.base.popover, p.base.ink, 7)),
            rgb(0xffffff).opacity(0.08),
        )
    } else {
        (
            rgb(p.base.ink).opacity(0.06),
            rgb(p.base.surface),
            rgb(p.base.ink).opacity(0.08),
        )
    };
    UiPalette {
        is_dark,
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
        accent: rgb(p.accent_ink),
        accent_fill: generated.then(|| rgb(p.accent.fill)),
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
        success: rgb(p.status.success.ink),
        info_tint: rgb(p.status.info.tint),
        segment_trough,
        segment_thumb: if generated {
            rgb(p.accent.selection)
        } else {
            segment_thumb
        },
        segment_thumb_border,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_buttons_and_labels_use_distinct_shared_colors() {
        for dark in [false, true] {
            let p = Palette::generated([251, 114, 153], dark);
            let widget = widget_palette(p, true);
            assert_eq!(widget.accent, rgb(p.accent_ink));
            assert_eq!(widget.accent_fill, Some(rgb(p.accent.fill)));
            assert_eq!(widget.segment_thumb, widget.selection);
            assert_eq!(widget.on_accent, rgb(p.on_accent));
            assert_eq!(widget.selection, rgb(p.accent.selection));
            assert_eq!(widget.player_accent, rgb(p.player_accent));
        }
    }

    #[test]
    fn widget_fallback_matches_default_dark_theme() {
        let settings = mobile_client::preferences::appearance::Appearance::default();
        assert_eq!(
            UiPalette::default(),
            widget_palette(
                Palette::new(settings.light, settings.dark, settings.accent, true),
                false
            )
        );
    }

    #[test]
    fn tv_font_tier_maps_scales_into_three_viewing_distance_tiers() {
        assert_eq!(tv_font_tier(None), 0);
        assert_eq!(tv_font_tier(Some(85)), 0);
        assert_eq!(tv_font_tier(Some(100)), 0);
        assert_eq!(tv_font_tier(Some(115)), 1);
        assert_eq!(tv_font_tier(Some(125)), 2);
        assert_eq!(TV_FONT_TIERS[0], ("标准", 100));
        assert_eq!(TV_FONT_TIERS[1], ("大", 115));
        assert_eq!(TV_FONT_TIERS[2], ("超大", 125));
    }

    #[test]
    fn light_glacier_palette_uses_icy_gray_trough_white_thumb_and_glacier_blue_accent() {
        let settings = mobile_client::preferences::appearance::Appearance::default();
        let light = widget_palette(
            Palette::new(settings.light, settings.dark, settings.accent, false),
            false,
        );
        assert!(!light.is_dark);
        assert_eq!(light.segment_trough, rgb(0x192e40).opacity(0.06));
        assert_eq!(light.segment_thumb, rgb(0xfafcff));
        assert_eq!(light.segment_thumb_border, rgb(0x192e40).opacity(0.08));
        assert_eq!(light.accent, rgb(0x165d95));
    }
}
