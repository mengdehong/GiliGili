use super::*;
use crate::theme::local;
use fields::choices;
use mobile_client::preferences::appearance::{Backdrop, EDGE, FONT_LIMIT, Import, Source};
use nsh_core::picker::{FilePickRequest, PickRequest, PickedStatus};
use ui_model::design::theme::generated;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Visual {
    Colors,
    Seed,
    Random,
    Wallpaper,
    ClearWallpaper,
    Blur,
    Mask,
    SurfaceOpacity,
    ChromeOpacity,
    Font,
    ClearFont,
}

pub(super) const GROUPS: &[Group] = {
    use Setting::{
        AccentColor, CardWidth, DayTheme, Density, FontSize, More, NightTheme, ThemeMode,
        Visual as V,
    };
    use Visual::*;
    &[
        (
            "主题与配色",
            &[
                ThemeMode,
                V(Colors),
                DayTheme,
                NightTheme,
                AccentColor,
                V(Seed),
                V(Random),
            ],
        ),
        (
            "背景壁纸",
            &[
                V(Wallpaper),
                V(ClearWallpaper),
                V(Blur),
                V(Mask),
                V(SurfaceOpacity),
                V(ChromeOpacity),
            ],
        ),
        (
            "排版与布局",
            &[
                V(Font),
                V(ClearFont),
                FontSize,
                Density,
                CardWidth(CardList::Browse),
                CardWidth(CardList::Search),
            ],
        ),
        ("导航", &[More(Detail::Navigation)]),
    ]
};

pub(super) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn parse(value: &str) -> Option<[u8; 3]> {
    let input = value.trim();
    let value = input.strip_prefix('#').unwrap_or(input);
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(value, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

impl Visual {
    pub(super) fn info(self) -> (&'static str, &'static str) {
        match self {
            Self::Colors => ("settings-color-source", "配色来源"),
            Self::Seed => ("settings-color-seed", "自定义主色"),
            Self::Random => ("settings-random-theme", "随机生成主题"),
            Self::Wallpaper => ("settings-wallpaper", "选择壁纸"),
            Self::ClearWallpaper => ("settings-clear-wallpaper", "移除壁纸"),
            Self::Blur => ("settings-wallpaper-blur", "背景模糊"),
            Self::Mask => ("settings-wallpaper-mask", "背景遮罩"),
            Self::SurfaceOpacity => ("settings-wallpaper-surface", "面板不透明度"),
            Self::ChromeOpacity => ("settings-wallpaper-chrome", "导航栏不透明度"),
            Self::Font => ("settings-font", "导入界面字体"),
            Self::ClearFont => ("settings-clear-font", "恢复系统字体"),
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Seed => "同时生成浅色和深色主题。",
            Self::Wallpaper => "仅在本机使用，壁纸和字体文件不随设置备份。",
            Self::Font => "支持 24 MiB 以内的 TTF 和 OTF 字体。字幕和弹幕单独设置。",
            _ => "",
        }
    }

    pub(super) fn field(self, p: &Preferences) -> Field {
        let a = p.appearance;
        let percent = |v| (v, format!("{v}%"));
        match self {
            Self::Colors => choices(
                a.source,
                [Source::Preset, Source::Generated, Source::Wallpaper].map(|s| (s, s.label())),
                |p, s| p.appearance.source = s,
            ),
            Self::Seed => Field::Link(a.seed.map(hex).unwrap_or_else(|| "设置".into())),
            Self::Random => Field::Link("换色".into()),
            Self::Wallpaper => Field::Link(
                if p.visuals.wallpaper().is_some() {
                    "更换"
                } else {
                    "未设置"
                }
                .into(),
            ),
            Self::Blur => choices(
                a.backdrop.blur,
                Backdrop::BLUR.map(|x| {
                    (
                        x,
                        if x == 0 {
                            "关闭".into()
                        } else {
                            format!("{x} dp")
                        },
                    )
                }),
                |p, x| p.appearance.backdrop.blur = x,
            ),
            Self::Mask => choices(a.backdrop.mask, Backdrop::MASK.map(percent), |p, x| {
                p.appearance.backdrop.mask = x
            }),
            Self::SurfaceOpacity => choices(
                a.backdrop.surface,
                Backdrop::OPACITY.map(percent),
                |p, x| p.appearance.backdrop.surface = x,
            ),
            Self::ChromeOpacity => {
                choices(a.backdrop.chrome, Backdrop::OPACITY.map(percent), |p, x| {
                    p.appearance.backdrop.chrome = x
                })
            }
            Self::ClearWallpaper | Self::ClearFont | Self::Font => Field::Link(String::new()),
        }
    }

    pub(super) fn effect(self) -> bool {
        matches!(
            self,
            Self::Blur | Self::Mask | Self::SurfaceOpacity | Self::ChromeOpacity
        )
    }

    pub(super) fn available(self, local: mobile_client::preferences::appearance::Local) -> bool {
        match self {
            Self::ClearWallpaper
            | Self::Blur
            | Self::Mask
            | Self::SurfaceOpacity
            | Self::ChromeOpacity => local.wallpaper().is_some(),
            Self::ClearFont => local.font().is_some(),
            _ => true,
        }
    }
}

pub(super) fn has_swatch(setting: Setting) -> bool {
    matches!(
        setting,
        Setting::DayTheme | Setting::NightTheme | Setting::AccentColor
    )
}

impl Editor {
    pub(super) fn swatch(
        self,
        setting: Setting,
        choice: impl Fn() -> Option<usize> + Copy + 'static,
    ) -> View {
        use ui_model::design::theme::{AccentChoice, DarkTheme, LightTheme, Palette};
        let palette = computed(move || {
            let mut a = self.shell.preferences.with(|p| p.appearance);
            let night = match setting {
                Setting::DayTheme => {
                    if let Some(t) = choice().and_then(|i| LightTheme::ALL.get(i)) {
                        a.light = *t
                    }
                    false
                }
                Setting::NightTheme => {
                    if let Some(t) = choice().and_then(|i| DarkTheme::ALL.get(i)) {
                        a.dark = *t
                    }
                    true
                }
                _ => {
                    if let Some((accent, _)) = choice().and_then(|i| AccentChoice::ALL.get(i)) {
                        a.accent = *accent
                    }
                    dark()
                }
            };
            Palette::new(a.light, a.dark, a.accent, night)
        });
        view()
            .flex_row()
            .flex_none()
            .w(px(36.))
            .h(px(17.))
            .rounded(px(4.))
            .overflow_hidden()
            .border_1()
            .border_color(tokens::hairline)
            .bg(move || rgb(palette.get().base.background))
            .child(
                view()
                    .h_full()
                    .w(px(9.))
                    .bg(move || rgb(palette.get().accent.fill)),
            )
            .child(
                view()
                    .h_full()
                    .w(px(12.))
                    .bg(move || rgb(palette.get().base.chrome)),
            )
    }

    pub(super) fn visual_action(self, item: Visual) -> bool {
        match item {
            Visual::Font | Visual::Wallpaper => self.import_visual(item),
            Visual::ClearFont => self.ask(Confirm::Font),
            Visual::ClearWallpaper => self.ask(Confirm::Wallpaper),
            Visual::Random => {
                let mut next = self.shell.preferences.get_untracked();
                let previous = next
                    .appearance
                    .active_seed(next.visuals)
                    .map_or(ui_model::design::ACCENT, |[r, g, b]| {
                        u32::from_be_bytes([0, r, g, b])
                    });
                next.appearance.seed = Some(generated::random_seed(previous));
                next.appearance.source = Source::Generated;
                self.persist(next)
            }
            Visual::Seed => self.edit_text(Setting::Visual(item)),
            _ => return false,
        }
        true
    }

    pub(super) fn submit_seed(self, value: &str) {
        let Some(seed) = parse(value) else {
            self.text
                .error
                .set("请输入六位十六进制颜色，如 #4385D9".into());
            return;
        };
        let mut p = self.shell.preferences.get_untracked();
        p.appearance.source = Source::Generated;
        p.appearance.seed = Some(seed);
        self.persist_then(p, move || self.close_text());
    }

    pub(super) fn choose_colors(self, mut next: Preferences) {
        match next.appearance.source {
            Source::Generated if next.appearance.seed.is_none() => {
                let a = next.appearance;
                let color =
                    ui_model::design::theme::Palette::new(a.light, a.dark, a.accent, dark())
                        .accent
                        .fill;
                let [_, r, g, b] = color.to_be_bytes();
                next.appearance.seed = Some([r, g, b]);
                self.persist(next);
            }
            Source::Wallpaper if next.visuals.seed().is_none() => {
                self.picker.set(None);
                self.message.set("请先选择有明显主色的壁纸".into());
            }
            _ => self.persist(next),
        }
    }

    fn import_visual(self, item: Visual) {
        self.busy.set(true);
        self.message.set(String::new());
        let expected = self.shell.preferences.get_untracked();
        self.save.start(async move {
            let result = self.pick_visual(item, expected).await;
            self.busy.set(false);
            match result {
                Ok(Some(p)) => {
                    self.shell.preferences.set(p);
                    self.message.set("已保存".into());
                }
                Ok(None) => {}
                Err(e) => {
                    self.shell
                        .preferences
                        .set(self.shell.client.get().preferences());
                    self.settings_error(e);
                }
            }
        })
    }

    async fn pick_visual(
        self,
        item: Visual,
        expected: Preferences,
    ) -> Result<Option<Preferences>, RequestError> {
        let client = self.shell.client.get();
        if item == Visual::Font {
            let request = FilePickRequest::default()
                .max_size(FONT_LIMIT as u64)
                .filter(FileFilter::new("界面字体", ["ttf", "otf"]));
            let Some(file) = pick_files(request).await.into_iter().next() else {
                return Ok(None);
            };
            if file.status != PickedStatus::Read {
                return Err(RequestError::Unavailable(
                    "请选择 24 MiB 以内的可读字体。".into(),
                ));
            }
            let (import, bytes) = client
                .read(Priority::Background, move |_| {
                    let bytes = file.data.bytes();
                    let import = Import::font(bytes, |data| nsh_core::font_family(data).is_ok())?;
                    Ok((import, bytes.to_vec()))
                })
                .await?;
            let name = local::register(bytes)
                .await
                .map_err(|e| RequestError::Unavailable(e.into()))?;
            let next = client.install_visual(expected, import).await?;
            local::prepare_font(name);
            return Ok(Some(next));
        }
        let mut request = PickRequest::default();
        request.max_dimension = Some(DevicePixels(EDGE as i32));
        let Some(file) = pick_images(request).await.into_iter().next() else {
            return Ok(None);
        };
        let (import, picture) = client
            .read(Priority::Background, move |_| {
                Import::wallpaper(file.data.bytes())
            })
            .await?;
        let next = client.install_visual(expected, import).await?;
        local::prepare_wallpaper(picture);
        Ok(Some(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colors_require_all_three_hex_channels() {
        assert_eq!(parse("#0651Fa"), Some([6, 81, 250]));
        assert_eq!(parse(" 0651Fa "), Some([6, 81, 250]));
        for bad in ["00", "red", "#12345678", "+#ffeeff", "中文", "++1234"] {
            assert!(parse(bad).is_none());
        }
    }
}
