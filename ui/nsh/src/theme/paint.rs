use mobile_client::preferences::{
    Preferences,
    appearance::{Appearance as Settings, AppearanceMode},
};
use nsh_core::prelude::*;
use ui_model::design::theme::Palette;

#[derive(Clone, Copy)]
struct Theme(Memo<Palette>);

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
    provide_context(Theme(computed(move || {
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
    })));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Background,
    Chrome,
    Popover,
    Surface,
    Input,
    Ink,
    Muted,
    Meta,
    Border,
    Hover,
    Pressed,
    Accent,
    PlayerAccent,
    AccentHover,
    AccentActive,
    Selection,
    OnAccent,
    Divider,
    Danger,
    DangerTint,
    Warning,
    WarningTint,
    InfoTint,
    Fixed(u32),
}

impl Tone {
    fn resolve(self, palette: &Palette) -> Rgba {
        let base = &palette.base;
        let color = rgb(match self {
            Self::Background => base.background,
            Self::Chrome => base.chrome,
            Self::Popover => base.popover,
            Self::Surface => base.surface,
            Self::Input => base.input,
            Self::Ink => base.ink,
            Self::Muted => base.muted,
            Self::Meta => base.meta,
            Self::Border => base.border,
            Self::Hover => base.hover,
            Self::Pressed => base.pressed,
            Self::Accent => palette.accent.fill,
            Self::PlayerAccent => palette.player_accent,
            Self::AccentHover => palette.accent.hover,
            Self::AccentActive => palette.accent.active,
            Self::Selection => palette.accent.selection,
            Self::OnAccent => palette.on_accent,
            Self::Divider => palette.divider,
            Self::Danger => palette.status.danger.ink,
            Self::DangerTint => palette.status.danger.tint,
            Self::Warning => palette.status.warning.ink,
            Self::WarningTint => palette.status.warning.tint,
            Self::InfoTint => palette.status.info.tint,
            Self::Fixed(color) => color,
        });
        if matches!(self, Self::Surface | Self::Chrome)
            && let Some(effect) = super::local::backdrop()
        {
            let opacity = if self == Self::Surface {
                effect.surface
            } else {
                effect.chrome
            };
            return color.opacity(f32::from(opacity) / 100.);
        }
        color
    }

    fn fallback(self) -> Rgba {
        let s = Settings::default();
        self.resolve(&Palette::new(s.light, s.dark, s.accent, true))
    }

    pub fn rgba(self) -> Rgba {
        use_context::<Theme>().map_or_else(
            || self.fallback(),
            |theme| theme.0.with(|p| self.resolve(p)),
        )
    }
}

impl From<u32> for Tone {
    fn from(color: u32) -> Self {
        Self::Fixed(color)
    }
}

impl IntoReactive<AdaptiveColor> for Tone {
    fn into_reactive(self) -> Reactive<AdaptiveColor> {
        match use_context::<Theme>() {
            Some(theme) => (move || theme.0.with(|p| self.resolve(p))).into_reactive(),
            None => Reactive::Static(self.fallback().into()),
        }
    }
}
