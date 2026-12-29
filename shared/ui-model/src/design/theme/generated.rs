use super::{AccentColors, Base, Palette, StatusColors};
use material_colors::{
    color::Rgb,
    dislike::is_disliked,
    hct::Hct,
    quantize::{Quantizer, QuantizerCelebi},
    score::Score,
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

pub struct Schemes {
    pub light: Palette,
    pub dark: Palette,
}

pub fn schemes(seed: [u8; 3]) -> Schemes {
    Schemes {
        light: Palette::generated(seed, false),
        dark: Palette::generated(seed, true),
    }
}

impl Palette {
    pub fn generated([r, g, b]: [u8; 3], dark: bool) -> Self {
        let source = Hct::new(Rgb::new(r, g, b));
        let chroma = if source.get_chroma() < 5. {
            0.
        } else {
            source.get_chroma().min(72.)
        };
        let color = |c, light, night| {
            Rgb::from(Hct::from(source.get_hue(), c, if dark { night } else { light })).as_u32()
        };
        let surface = |light, night| color((chroma * 0.07).min(4.), light, night);
        let text = |light, night| color((chroma * 0.15).min(8.), light, night);
        let muted = text(32., 78.);
        let fill = color(chroma, 46., 75.);
        Self {
            base: Base {
                background: surface(98., 8.),
                chrome: surface(94., 12.),
                surface: surface(96., 10.),
                popover: surface(100., 16.),
                ink: text(12., 94.),
                muted,
                meta: text(39., 70.),
                input: text(55., 50.),
                scrollbar_hover: muted,
                border: surface(85., 25.),
                hover: surface(92., 18.),
                pressed: surface(89., 23.),
            },
            status: if dark {
                StatusColors::DARK
            } else {
                StatusColors::LIGHT
            },
            accent: AccentColors {
                fill,
                hover: color(chroma, 42., 80.),
                active: color(chroma, 38., 70.),
                selection: color(chroma * 0.32, 91., 22.),
            },
            accent_ink: color(chroma, 37., 78.),
            on_accent: text(100., 10.),
            divider: if dark { 0xffffff } else { 0 },
            player_accent: if dark { fill } else { color(chroma, 75., 75.) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_seeds_stay_neutral_and_vivid_seeds_keep_their_chroma() {
        for dark in [false, true] {
            for gray in [0, 80, 128, 230, 255] {
                let p = Palette::generated([gray; 3], dark);
                for color in [
                    p.base.background,
                    p.base.chrome,
                    p.accent.fill,
                    p.accent.selection,
                    p.player_accent,
                ] {
                    let [_, r, g, b] = color.to_be_bytes();
                    assert!(r == g && g == b, "#{color:06x}");
                }
            }
        }
        for seed in [[251, 114, 153], [56, 120, 237], [50, 188, 119]] {
            let fill = Palette::generated(seed, false).accent.fill;
            let result = Hct::new(Rgb::from_u32(fill));
            let source = Hct::new(Rgb::new(seed[0], seed[1], seed[2]));
            assert!(result.get_chroma() > 45.);
            assert!((result.get_hue() - source.get_hue()).abs() < 2.);
        }
    }

    fn check_contrast(ink: u32, background: u32, minimum: f64) {
        let y = |color| material_colors::color::Xyz::from(Rgb::from_u32(color)).y;
        let (a, b) = (y(ink), y(background));
        let ratio = (a.max(b) + 5.) / (a.min(b) + 5.);
        assert!(ratio >= minimum, "#{ink:06x} on #{background:06x}: {ratio:.2}");
    }

    fn check_palette(p: Palette) {
        let base = p.base;
        let fills = [p.accent.fill, p.accent.hover, p.accent.active];
        for fill in fills {
            check_contrast(p.on_accent, fill, 4.5);
        }
        check_contrast(p.on_accent, base.input, 3.);
        let surfaces = [base.background, base.surface, base.chrome, base.popover];
        for bg in surfaces {
            check_contrast(base.input, bg, 3.);
        }
        for bg in surfaces
            .into_iter()
            .chain([base.hover, base.pressed, p.accent.selection])
        {
            for ink in [base.ink, base.muted, base.meta, p.accent_ink] {
                check_contrast(ink, bg, 4.5);
            }
            for fill in fills {
                check_contrast(fill, bg, 3.);
            }
        }
    }

    #[test]
    fn generated_text_and_buttons_are_readable_across_hues_and_states() {
        let channels = [0, 64, 128, 192, 255];
        for r in channels {
            for g in channels {
                for b in channels {
                    let pair = schemes([r, g, b]);
                    check_palette(pair.light);
                    check_palette(pair.dark);
                }
            }
        }
    }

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
