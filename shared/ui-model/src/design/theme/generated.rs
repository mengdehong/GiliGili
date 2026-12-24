use super::{AccentColors, Base, Palette, StatusColors, shade};
use material_colors::{
    color::Rgb,
    dislike::is_disliked,
    hct::Hct,
    quantize::{Quantizer, QuantizerCelebi},
    scheme::Scheme,
    score::Score,
    theme::{Schemes, ThemeBuilder},
};
use std::hash::{BuildHasher, RandomState};

pub fn random_seed(previous: u32) -> [u8; 3] {
    let hue = Hct::new(Rgb::from_u32(previous)).get_hue();
    let offset = 60 + RandomState::new().hash_one(previous) % 241;
    let mut color = Hct::from((hue + offset as f64) % 360., 54., 55.);
    if is_disliked(&color) {
        color.set_tone(72.);
    }
    let rgb = Rgb::from(color);
    [rgb.red, rgb.green, rgb.blue]
}

pub fn wallpaper_seed(samples: impl IntoIterator<Item = [u8; 3]>) -> Option<[u8; 3]> {
    let pixels: Vec<_> = samples.into_iter().map(|[r, g, b]| Rgb::new(r, g, b)).collect();
    if pixels.is_empty() {
        return None;
    }
    let quantized = QuantizerCelebi::quantize(&pixels, 128);
    let ranked = Score::score(&quantized.color_to_count, None, Some(Rgb::default()), None);
    let seed = ranked.into_iter().find(|color| {
        let hct: Hct = (*color).into();
        hct.get_chroma() >= 12. && !is_disliked(&hct)
    })?;
    Some([seed.red, seed.green, seed.blue])
}

pub fn schemes([r, g, b]: [u8; 3]) -> Schemes {
    ThemeBuilder::with_source(Rgb::new(r, g, b)).build().schemes
}

impl Base {
    pub fn from_scheme(scheme: &Scheme, dark: bool) -> Self {
        let background = scheme.surface.as_u32();
        let ink = scheme.on_surface.as_u32();
        let muted = scheme.on_surface_variant.as_u32();
        Self {
            background,
            chrome: scheme.surface_container.as_u32(),
            surface: scheme.surface_container_low.as_u32(),
            popover: if dark {
                scheme.surface_container_high.as_u32()
            } else {
                scheme.surface_container_lowest.as_u32()
            },
            ink,
            muted,
            meta: shade(muted, background, 15),
            input: scheme.outline.as_u32(),
            scrollbar_hover: muted,
            border: scheme.outline_variant.as_u32(),
            hover: shade(background, ink, 8),
            pressed: shade(background, ink, 13),
        }
    }
}

impl Palette {
    pub fn generated(seed: [u8; 3], dark: bool) -> Self {
        let pair = schemes(seed);
        let scheme = if dark { &pair.dark } else { &pair.light };
        let base = Base::from_scheme(scheme, dark);
        let fill = scheme.primary.as_u32();
        Self {
            base,
            status: if dark {
                StatusColors::DARK
            } else {
                StatusColors::LIGHT
            },
            accent: AccentColors {
                fill,
                hover: shade(fill, base.ink, 10),
                active: shade(fill, base.ink, 18),
                selection: scheme.primary_container.as_u32(),
            },
            on_accent: scheme.on_primary.as_u32(),
            divider: if dark { 0xffffff } else { 0 },
            player_accent: pair.dark.primary.as_u32(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_needs_a_visible_color_and_keeps_player_controls_bright() {
        assert_eq!(wallpaper_seed([]), None);
        assert_eq!(wallpaper_seed([[92, 92, 92]; 12]), None);
        let seed = [56, 120, 237];
        assert_eq!(wallpaper_seed([seed; 12]), Some(seed));
        let light = Palette::generated(seed, false);
        let dark = Palette::generated(seed, true);
        assert!(dark.base.ink > dark.base.background);
        assert!(light.base.ink < light.base.background);
        assert_eq!(light.player_accent, dark.accent.fill);
        assert_ne!(dark.accent.fill, light.accent.fill);
    }
}
