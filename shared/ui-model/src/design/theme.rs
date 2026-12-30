pub mod generated;

pub mod wallpaper {
    use std::ops::RangeInclusive;

    pub const BLUR: RangeInclusive<u8> = 0..=60;
    pub const MASK: RangeInclusive<u8> = 0..=90;
    pub const OPACITY: RangeInclusive<u8> = 0..=100;
    pub const DEFAULT_BLUR: u8 = 24;
    pub const DEFAULT_MASK: u8 = 65;
    pub const DEFAULT_CHROME_OPACITY: u8 = 20;

    pub fn interface_opacity(value: Option<u8>, dark: bool) -> u8 {
        value.unwrap_or(if dark { 25 } else { 30 }).min(*OPACITY.end())
    }
}

use app_core::segments::Category;
use serde::{Deserialize, Serialize};
use crate::design;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearanceMode {
    System,
    Light,
    #[default]
    Dark,
}

impl AppearanceMode {
    pub const ALL: [(Self, &'static str); 3] =
        [(Self::System, "跟随系统"), (Self::Light, "浅色"), (Self::Dark, "深色")];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LightTheme {
    #[serde(rename = "cool")]
    Glacier,
    White,
    #[serde(rename = "light")]
    Warm,
    Mint,
    #[serde(rename = "generated_light")]
    Generated,
}

impl Default for LightTheme {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl LightTheme {
    pub const DEFAULT: Self = Self::Glacier;
    pub const ALL: [Self; 4] = [Self::Glacier, Self::White, Self::Warm, Self::Mint];

    pub fn label(self) -> &'static str {
        match self {
            Self::Glacier => "冰川蓝",
            Self::White => "纯白",
            Self::Warm => "暖白",
            Self::Mint => "薄荷",
            Self::Generated => "生成主题",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DarkTheme {
    #[serde(rename = "dark")]
    Default,
    Black,
    Pine,
    #[serde(rename = "generated_dark")]
    Generated,
}

impl Default for DarkTheme {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl DarkTheme {
    pub const DEFAULT: Self = Self::Default;
    pub const ALL: [Self; 3] = [Self::Default, Self::Black, Self::Pine];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "默认深色",
            Self::Black => "纯黑（OLED）",
            Self::Pine => "松林",
            Self::Generated => "生成主题",
        }
    }
}

pub const fn shade(color: u32, toward: u32, percent: u32) -> u32 {
    const fn channel(color: u32, toward: u32, shift: u32, percent: u32) -> u32 {
        let a = (color >> shift) & 0xff;
        let b = (toward >> shift) & 0xff;
        ((a * (100 - percent) + b * percent + 50) / 100) << shift
    }
    channel(color, toward, 16, percent)
        | channel(color, toward, 8, percent)
        | channel(color, toward, 0, percent)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StatusColor {
    pub ink: u32,
    pub tint: u32,
    pub on_fill: u32,
}

impl StatusColor {
    const fn new(ink: u32, tint: u32, on_fill: u32) -> Self {
        Self { ink, tint, on_fill }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Base {
    pub background: u32,
    pub chrome: u32,
    pub surface: u32,
    pub popover: u32,
    pub ink: u32,
    pub muted: u32,
    pub meta: u32,
    pub input: u32,
    pub scrollbar_hover: u32,
    pub border: u32,
    pub hover: u32,
    pub pressed: u32,
}

impl Base {
    const GLACIER: Self = Self {
        background: 0xf4f9fd,
        chrome: 0xe6f1fa,
        surface: 0xfafcff,
        popover: 0xffffff,
        ink: 0x192e40,
        muted: 0x486176,
        meta: 0x546b80,
        input: 0x76899a,
        scrollbar_hover: 0x486176,
        border: shade(0xf4f9fd, 0, 9),
        hover: 0xe0ebf4,
        pressed: 0xd4e2ef,
    };
    const WHITE: Self = Self {
        background: 0xffffff,
        chrome: 0xf4f4f5,
        surface: 0xf8f8f9,
        popover: 0xffffff,
        ink: 0x242426,
        muted: 0x5c5c60,
        meta: 0x68686c,
        input: 0x86868b,
        scrollbar_hover: 0x5c5c60,
        border: shade(0xffffff, 0, 9),
        hover: 0xededee,
        pressed: 0xe3e3e5,
    };
    const WARM: Self = Self {
        background: 0xfaf9f6,
        chrome: 0xefeeea,
        surface: 0xfaf9f6,
        popover: 0xffffff,
        ink: 0x24292d,
        muted: 0x585f65,
        meta: 0x626c75,
        input: 0x888880,
        scrollbar_hover: 0x585f65,
        border: shade(0xfaf9f6, 0, 9),
        hover: 0xe8e7e1,
        pressed: 0xdfded7,
    };
    const MINT: Self = Self {
        background: 0xf7faf9,
        chrome: 0xeaf2ef,
        surface: 0xfbfcfc,
        popover: 0xffffff,
        ink: 0x20312e,
        muted: 0x50635f,
        meta: 0x5b6c69,
        input: 0x7a8a86,
        scrollbar_hover: 0x50635f,
        border: shade(0xf7faf9, 0, 9),
        hover: 0xe3ede9,
        pressed: 0xd8e5e0,
    };
    pub const DARK: Self = Self {
        background: design::BG,
        chrome: design::CHROME,
        popover: design::POPOVER,
        surface: design::SURFACE,
        input: design::INPUT,
        ink: design::INK,
        muted: design::MUTED,
        meta: design::META,
        border: design::BORDER,
        hover: design::HOVER,
        pressed: design::PRESSED,
        scrollbar_hover: design::SCROLLBAR_HOVER,
    };
    const BLACK: Self = Self {
        background: 0x000000,
        chrome: 0x000000,
        popover: 0x151719,
        surface: 0x0d0f11,
        hover: 0x1b1e22,
        pressed: 0x282d33,
        ..Self::DARK
    };
    const PINE: Self = Self {
        background: 0x1e2625,
        chrome: 0x171e1d,
        popover: 0x293331,
        surface: 0x222c2a,
        input: 0x707f7c,
        ink: 0xecf2f0,
        muted: 0xa0afab,
        meta: 0x909f9b,
        border: 0x34403e,
        hover: 0x2c3735,
        pressed: 0x374341,
        scrollbar_hover: 0xacbbb7,
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Blue,
    Jade,
    Custom(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AccentColors {
    pub fill: u32,
    pub hover: u32,
    pub active: u32,
    pub selection: u32,
}

impl Accent {
    pub const fn colors(self, dark: bool) -> AccentColors {
        match (self, dark) {
            (Self::Custom(fill), _) => AccentColors {
                fill,
                hover: shade(fill, 0xffffff, 10),
                active: shade(fill, 0, 10),
                selection: shade(Base::DARK.background, fill, 15),
            },
            (Self::Blue, false) => AccentColors {
                fill: 0x165d95,
                hover: 0x226da5,
                active: 0x124f80,
                selection: 0xdeeefc,
            },
            (Self::Blue, true) => AccentColors {
                fill: design::ACCENT,
                hover: design::ACCENT_HOVER,
                active: design::ACCENT_ACTIVE,
                selection: design::SELECTION,
            },
            (Self::Jade, false) => AccentColors {
                fill: 0x11695c,
                hover: 0x19796a,
                active: 0x0c594e,
                selection: 0xd9efe9,
            },
            (Self::Jade, true) => AccentColors {
                fill: 0x75cebb,
                hover: 0x8bd9c8,
                active: 0x61b5a4,
                selection: 0x263f39,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StatusColors {
    pub danger: StatusColor,
    pub warning: StatusColor,
    pub success: StatusColor,
    pub info: StatusColor,
    pub author_badge: StatusColor,
}

impl StatusColors {
    pub const LIGHT: Self = Self {
        danger: StatusColor::new(0x973740, 0xf5e6e5, 0xfff8f7),
        warning: StatusColor::new(0x7c5117, 0xf5eddc, 0xfffaf1),
        success: StatusColor::new(0x2d634a, 0xe7efe8, 0xf7fbf7),
        info: StatusColor::new(0x2a5e83, 0xe6eff5, 0xf7fbff),
        author_badge: StatusColor::new(0x0071bf, 0xe3f3ff, 0xffffff),
    };
    pub const DARK: Self = Self {
        danger: StatusColor::new(
            design::status::DANGER,
            design::status::DANGER_TINT,
            design::status::DANGER_ON_FILL,
        ),
        warning: StatusColor::new(
            design::status::WARNING,
            design::status::WARNING_TINT,
            design::status::WARNING_ON_FILL,
        ),
        success: StatusColor::new(
            design::status::SUCCESS,
            design::status::SUCCESS_TINT,
            design::status::SUCCESS_ON_FILL,
        ),
        info: StatusColor::new(
            design::status::INFO,
            design::status::INFO_TINT,
            design::status::INFO_ON_FILL,
        ),
        author_badge: StatusColor::new(design::ACCENT, 0x223b50, 0x0c1b29),
    };
}

impl LightTheme {
    pub const fn palette(self) -> (Base, Accent) {
        match self {
            LightTheme::Glacier | LightTheme::Generated => (Base::GLACIER, Accent::Blue),
            LightTheme::White => (Base::WHITE, Accent::Blue),
            LightTheme::Warm => (Base::WARM, Accent::Blue),
            LightTheme::Mint => (Base::MINT, Accent::Jade),
        }
    }
}

impl DarkTheme {
    pub const fn palette(self) -> (Base, Accent) {
        match self {
            DarkTheme::Default | DarkTheme::Generated => (Base::DARK, Accent::Blue),
            DarkTheme::Black => (Base::BLACK, Accent::Blue),
            DarkTheme::Pine => (Base::PINE, Accent::Jade),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentChoice {
    #[default]
    Theme,
    Blue,
    Jade,
    Rose,
    Violet,
    Amber,
}

impl AccentChoice {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Theme, "跟随主题"),
        (Self::Blue, "天蓝"),
        (Self::Jade, "青绿"),
        (Self::Rose, "樱粉"),
        (Self::Violet, "紫罗兰"),
        (Self::Amber, "琥珀"),
    ];

    fn colors(self, dark: bool, base: Base, family: Accent) -> AccentColors {
        let fill = match self {
            Self::Theme => return family.colors(dark),
            Self::Blue => return Accent::Blue.colors(dark),
            Self::Jade => return Accent::Jade.colors(dark),
            Self::Rose => {
                if dark {
                    0xff9dba
                } else {
                    0xa02959
                }
            }
            Self::Violet => {
                if dark {
                    0xc0afff
                } else {
                    0x6540ac
                }
            }
            Self::Amber => {
                if dark {
                    0xf6ba6b
                } else {
                    0x884608
                }
            }
        };
        AccentColors {
            fill,
            hover: shade(fill, base.ink, 12),
            active: shade(fill, base.ink, 20),
            selection: shade(base.background, fill, 13),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub base: Base,
    pub status: StatusColors,
    pub accent: AccentColors,
    pub accent_ink: u32,
    pub on_accent: u32,
    pub divider: u32,
    pub player_accent: u32,
}

impl Palette {
    pub fn new(light: LightTheme, night: DarkTheme, accent: AccentChoice, dark: bool) -> Palette {
        let (base, family) = if dark { night.palette() } else { light.palette() };
        let colors = accent.colors(dark, base, family);
        Palette {
            base,
            status: if dark {
                StatusColors::DARK
            } else {
                StatusColors::LIGHT
            },
            accent: colors,
            accent_ink: colors.fill,
            on_accent: if dark { 0x0c1b29 } else { 0xffffff },
            player_accent: accent.colors(true, night.palette().0, night.palette().1).fill,
            divider: if dark { 0xffffff } else { 0x0 },
        }
    }
}

pub fn segment_color(category: Category) -> u32 {
    match category {
        Category::Sponsor => 0x26956c,
        Category::Selfpromo => 0xc86298,
        Category::ExclusiveAccess => 0xaa6949,
        Category::Interaction => 0x976ed1,
        Category::PoiHighlight => 0x3b89cc,
        Category::Intro => 0xba8133,
        Category::Outro => 0xc76b57,
        Category::Preview => 0x647fc8,
        Category::Padding => 0x858b95,
        Category::Filler => 0x8b902e,
        Category::MusicOfftopic => 0x319191,
        Category::Jumpscare => 0xd25669,
    }
}
