use nsh_core::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiPalette {
    pub background: Rgba,
    pub chrome: Rgba,
    pub popover: Rgba,
    pub surface: Rgba,
    pub input: Rgba,
    pub ink: Rgba,
    pub muted: Rgba,
    pub meta: Rgba,
    pub border: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    pub accent: Rgba,
    pub player_accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_active: Rgba,
    pub selection: Rgba,
    pub on_accent: Rgba,
    pub divider: Rgba,
    pub danger: Rgba,
    pub danger_tint: Rgba,
    pub warning: Rgba,
    pub warning_tint: Rgba,
    pub info_tint: Rgba,
}

impl Default for UiPalette {
    fn default() -> Self {
        Self {
            background: rgb(0x202429),
            chrome: rgb(0x191d21),
            popover: rgb(0x292e34),
            surface: rgb(0x22272c),
            input: rgb(0x727b85),
            ink: rgb(0xeceff1),
            muted: rgb(0x9ca3af),
            meta: rgb(0x8b949f),
            border: rgb(0x343a42),
            hover: rgb(0x2c3239),
            pressed: rgb(0x383f47),
            accent: rgb(0x5ab8ff),
            player_accent: rgb(0x5ab8ff),
            accent_hover: rgb(0x6cc4ff),
            accent_active: rgb(0x489bd9),
            selection: rgb(0x243b4d),
            on_accent: rgb(0x0c1b29),
            divider: rgb(0xffffff),
            danger: rgb(0xf39c9d),
            danger_tint: rgb(0x3b282d),
            warning: rgb(0xe9bd73),
            warning_tint: rgb(0x392f21),
            info_tint: rgb(0x253644),
        }
    }
}

#[derive(Clone, Copy)]
struct Theme(Memo<UiPalette>);

pub fn provide_palette(palette: Memo<UiPalette>) {
    provide_context(Theme(palette));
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
    pub fn resolve(self, palette: &UiPalette) -> Rgba {
        match self {
            Self::Background => palette.background,
            Self::Chrome => palette.chrome,
            Self::Popover => palette.popover,
            Self::Surface => palette.surface,
            Self::Input => palette.input,
            Self::Ink => palette.ink,
            Self::Muted => palette.muted,
            Self::Meta => palette.meta,
            Self::Border => palette.border,
            Self::Hover => palette.hover,
            Self::Pressed => palette.pressed,
            Self::Accent => palette.accent,
            Self::PlayerAccent => palette.player_accent,
            Self::AccentHover => palette.accent_hover,
            Self::AccentActive => palette.accent_active,
            Self::Selection => palette.selection,
            Self::OnAccent => palette.on_accent,
            Self::Divider => palette.divider,
            Self::Danger => palette.danger,
            Self::DangerTint => palette.danger_tint,
            Self::Warning => palette.warning,
            Self::WarningTint => palette.warning_tint,
            Self::InfoTint => palette.info_tint,
            Self::Fixed(color) => rgb(color),
        }
    }

    pub fn rgba(self) -> Rgba {
        use_context::<Theme>().map_or_else(
            || self.resolve(&UiPalette::default()),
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
            None => Reactive::Static(self.resolve(&UiPalette::default()).into()),
        }
    }
}
