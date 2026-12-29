use std::{
    borrow::Cow,
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use app_core::backup::{CustomFont, FontChange, FontFile, LocalData};
use gpui_kit::{FontWeight, Global, TextSystem, component::Theme, font};
use ui_core::preferences::Settings;

const DEFAULT_FAMILIES: [&str; 5] = [
    "Noto Sans CJK SC",
    "Microsoft YaHei UI",
    "PingFang SC",
    "Noto Sans SC",
    "WenQuanYi Micro Hei",
];
const MISSING_FONT_FAMILY: &str = "giligili-font-that-is-not-installed";
const GPUI_FALLBACK_FAMILIES: [&str; 10] = [
    ".ZedMono",
    ".ZedSans",
    "Helvetica",
    "Segoe UI",
    "Ubuntu",
    "Adwaita Sans",
    "Cantarell",
    "Noto Sans",
    "DejaVu Sans",
    "Arial",
];

pub struct InterfaceFonts {
    text: Arc<TextSystem>,
    custom_family: Option<String>,
    fallback_family: String,
    default: OnceLock<String>,
    installed: OnceLock<Vec<String>>,
    probed: RefCell<HashMap<String, bool>>,
    loaded: Option<u64>,
    stored: Option<FontFile>,
}

impl Global for InterfaceFonts {}

pub struct PreparedInterfaceFonts {
    custom_family: Option<String>,
    stored: Option<FontFile>,
    result: Result<(), String>,
}

impl InterfaceFonts {
    pub fn prepare(local: &dyn LocalData<Settings>, text: &TextSystem) -> PreparedInterfaceFonts {
        let mut stored = None;
        let mut custom_family = None;
        let result = local.load_font().and_then(|font| {
            if let Some(CustomFont { file, bytes, family }) = font {
                stored = Some(file);
                text.add_fonts(vec![Cow::Owned(bytes)])
                    .map_err(|_| "无法加载自定义字体。".to_owned())?;
                custom_family = Some(family);
            }
            Ok(())
        });
        PreparedInterfaceFonts { custom_family, stored, result }
    }

    pub fn install(
        PreparedInterfaceFonts { custom_family, stored, result }: PreparedInterfaceFonts,
        cx: &mut gpui_kit::App,
    ) -> Result<(), String> {
        let default = OnceLock::new();
        if let Some(family) = &custom_family {
            let _ = default.set(family.clone());
        }
        let fallback_family = Theme::global(cx).font_family.to_string();
        cx.set_global(Self {
            text: cx.text_system().clone(),
            custom_family,
            fallback_family,
            default,
            installed: OnceLock::new(),
            probed: RefCell::new(HashMap::new()),
            loaded: stored.as_ref().map(|file| file.content_id),
            stored,
        });
        result
    }

    pub fn prewarm(&self, settings: &Settings, cx: &gpui_kit::App) {
        let family = font(self.resolve(settings).to_owned());
        let text = cx.text_system().clone();
        cx.background_executor()
            .spawn(async move {
                text.prewarm_fonts(&[FontWeight::NORMAL, FontWeight::MEDIUM, FontWeight::SEMIBOLD].map(
                    |weight| {
                        let mut face = family.clone();
                        face.weight = weight;
                        face
                    },
                ));
            })
            .detach();
    }

    pub fn default_family(&self) -> &str {
        self.default.get_or_init(|| {
            if let Some(family) = &self.custom_family {
                return family.clone();
            }
            DEFAULT_FAMILIES
                .into_iter()
                .find(|family| self.has_family(family))
                .map(str::to_owned)
                .unwrap_or_else(|| self.fallback_family.clone())
        })
    }

    pub fn installed_families(&self) -> &[String] {
        self.installed.get_or_init(|| self.text.all_font_names())
    }

    pub fn stored_font(&self) -> Option<&FontFile> {
        self.stored.as_ref()
    }

    pub fn apply_change(change: FontChange, cx: &mut gpui_kit::App) {
        cx.global_mut::<Self>().stored = match change {
            FontChange::Installed(file) => Some(file),
            FontChange::Removed => None,
        };
    }

    pub fn restart_needed(&self) -> bool {
        self.loaded != self.stored.as_ref().map(|file| file.content_id)
    }

    pub fn selected<'a>(&'a self, settings: &'a Settings) -> Option<&'a str> {
        settings.font_family.as_deref().filter(|name| self.has_family(name))
    }

    pub fn resolve<'a>(&'a self, settings: &'a Settings) -> &'a str {
        self.selected(settings).unwrap_or_else(|| self.default_family())
    }

    fn has_family(&self, name: &str) -> bool {
        if self.custom_family.as_deref() == Some(name) {
            return true;
        }
        if let Some(installed) = self.installed.get() {
            return has_family(installed, name);
        }
        if let Some(&found) = self.probed.borrow().get(name) {
            return found;
        }
        let found = probe_family(&self.text, name);
        self.probed.borrow_mut().insert(name.to_owned(), found);
        found
    }
}

fn has_family(installed: &[String], name: &str) -> bool {
    installed.binary_search_by(|family| family.as_str().cmp(name)).is_ok()
}

fn probe_family(text: &TextSystem, family: &str) -> bool {
    let missing = text.resolve_font(&font(MISSING_FONT_FAMILY));
    let fallback = text.get_font_for_id(missing);
    if fallback
        .as_ref()
        .is_some_and(|resolved| resolved.family.as_ref() == MISSING_FONT_FAMILY)
    {
        return false;
    }
    let resolved = text.resolve_font(&font(family));
    resolved != missing
        || (GPUI_FALLBACK_FAMILIES.contains(&family)
            && fallback
                .as_ref()
                .is_some_and(|resolved| resolved.family.as_ref() == family))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io,
        path::Path,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use app_core::backup::{BackupInput, Format, PreparedImport, UninstallData};
    use gpui::{
        Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, Pixels,
        PlatformTextSystem, RenderGlyphParams, Size, TextRenderingMode, point, size,
    };

    struct CountingTextSystem {
        families: Vec<String>,
        all_names_calls: AtomicUsize,
        font_id_calls: AtomicUsize,
    }

    impl CountingTextSystem {
        fn new(families: &[&str]) -> Self {
            Self {
                families: families.iter().map(|&name| name.to_owned()).collect(),
                all_names_calls: AtomicUsize::new(0),
                font_id_calls: AtomicUsize::new(0),
            }
        }
    }

    impl PlatformTextSystem for CountingTextSystem {
        fn add_fonts(&self, _: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
            Ok(())
        }

        fn all_font_names(&self) -> Vec<String> {
            self.all_names_calls.fetch_add(1, Ordering::SeqCst);
            self.families.clone()
        }

        fn font_id(&self, descriptor: &Font) -> gpui::Result<FontId> {
            self.font_id_calls.fetch_add(1, Ordering::SeqCst);
            self.families
                .iter()
                .position(|name| name.as_str() == descriptor.family.as_ref())
                .map(|index| FontId(index + 1))
                .ok_or_else(|| io::Error::other("missing font").into())
        }

        fn font_metrics(&self, _: FontId) -> FontMetrics {
            FontMetrics {
                units_per_em: 1000,
                ascent: 800.0,
                descent: -200.0,
                line_gap: 0.0,
                underline_position: -100.0,
                underline_thickness: 50.0,
                cap_height: 700.0,
                x_height: 500.0,
                bounding_box: Bounds {
                    origin: point(0.0, 0.0),
                    size: size(1000.0, 1000.0),
                },
            }
        }

        fn typographic_bounds(&self, _: FontId, _: GlyphId) -> gpui::Result<Bounds<f32>> {
            Ok(Bounds::default())
        }

        fn advance(&self, _: FontId, _: GlyphId) -> gpui::Result<Size<f32>> {
            Ok(Size::default())
        }

        fn glyph_for_char(&self, _: FontId, _: char) -> Option<GlyphId> {
            None
        }

        fn glyph_raster_bounds(&self, _: &RenderGlyphParams) -> gpui::Result<Bounds<DevicePixels>> {
            Ok(Bounds::default())
        }

        fn rasterize_glyph(
            &self,
            _: &RenderGlyphParams,
            _: Bounds<DevicePixels>,
        ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
            Ok((Size::default(), Vec::new()))
        }

        fn layout_line(&self, _: &str, font_size: Pixels, _: &[FontRun]) -> LineLayout {
            LineLayout { font_size, ..Default::default() }
        }

        fn recommended_rendering_mode(&self, _: FontId, _: Pixels) -> TextRenderingMode {
            TextRenderingMode::Grayscale
        }
    }

    struct StubLocal {
        custom: Option<(&'static str, &'static str)>,
    }

    impl LocalData<Settings> for StubLocal {
        fn load_settings(&self) -> io::Result<Settings> {
            Ok(Settings::default())
        }
        fn save_settings(&self, _: &Settings) -> io::Result<()> {
            Ok(())
        }
        fn encode_backup(&self, _: Format, _: &Settings) -> Result<Vec<u8>, String> {
            Err(String::new())
        }
        fn write_backup(&self, _: Format, _: &Path, _: &Settings) -> Result<(), String> {
            Err(String::new())
        }
        fn prepare_backup(
            &self,
            _: Format,
            _: BackupInput<'_>,
        ) -> Result<Box<dyn PreparedImport<Settings>>, String> {
            Err(String::new())
        }
        fn prepare_settings_reset(&self) -> Box<dyn PreparedImport<Settings>> {
            struct Noop;
            impl PreparedImport<Settings> for Noop {
                fn confirmation(&self) -> String {
                    String::new()
                }
                fn apply(
                    self: Box<Self>,
                    _: &Settings,
                ) -> Result<app_core::backup::ApplyReport<Settings>, String> {
                    Err(String::new())
                }
            }
            Box::new(Noop)
        }
        fn load_font(&self) -> Result<Option<CustomFont>, String> {
            Ok(self.custom.map(|(name, family)| CustomFont {
                file: FontFile { name: name.to_owned(), content_id: 99 },
                bytes: vec![1, 2, 3],
                family: family.to_owned(),
            }))
        }
        fn install_font(&self, _: &Path) -> Result<FontFile, String> {
            Err(String::new())
        }
        fn remove_font(&self) -> Result<(), String> {
            Ok(())
        }
        fn schedule_reset(&self) -> io::Result<()> {
            Ok(())
        }
        fn run_pending_reset(&self) -> Result<bool, String> {
            Ok(false)
        }
        fn record_error(&self, _: &str, _: &str) {}
        fn error_log_directory(&self) -> io::Result<std::path::PathBuf> {
            Err(io::Error::other("unused"))
        }
        fn error_log_size(&self) -> io::Result<u64> {
            Ok(0)
        }
        fn read_error_log(&self) -> io::Result<String> {
            Ok(String::new())
        }
        fn clear_error_log(&self) -> io::Result<()> {
            Ok(())
        }
        fn uninstall_data_size(&self, _: UninstallData) -> io::Result<u64> {
            Ok(0)
        }
    }

    #[test]
    fn startup_defers_all_font_names_and_resolves_cjk_and_fallback_families() {
        let platform = Arc::new(CountingTextSystem::new(&["Noto Sans", "PingFang SC", "Custom Mono"]));
        let app = gpui_kit::TestAppContext::build_with_text_system(
            gpui_kit::TestDispatcher::new(0),
            None,
            platform.clone(),
        );
        app.update(|cx| {
            gpui_kit::init(cx);
            let prepared = InterfaceFonts::prepare(&StubLocal { custom: None }, cx.text_system());
            assert_eq!(platform.all_names_calls.load(Ordering::SeqCst), 0);
            InterfaceFonts::install(prepared, cx).unwrap();
            assert_eq!(platform.all_names_calls.load(Ordering::SeqCst), 0);

            let fonts = cx.global::<InterfaceFonts>();
            assert_eq!(fonts.resolve(&Settings::default()), "PingFang SC");
            assert_eq!(
                fonts.selected(&Settings {
                    font_family: Some("Noto Sans".into()),
                    ..Default::default()
                }),
                Some("Noto Sans")
            );
            assert_eq!(
                fonts.selected(&Settings {
                    font_family: Some("Custom Mono".into()),
                    ..Default::default()
                }),
                Some("Custom Mono")
            );
            assert_eq!(
                fonts.selected(&Settings {
                    font_family: Some("Helvetica".into()),
                    ..Default::default()
                }),
                None
            );
            assert_eq!(
                fonts.selected(&Settings {
                    font_family: Some("Missing".into()),
                    ..Default::default()
                }),
                None
            );
            assert_eq!(platform.all_names_calls.load(Ordering::SeqCst), 0);

            let installed = fonts.installed_families();
            assert_eq!(installed, &["Custom Mono", "Noto Sans", "PingFang SC"]);
            assert_eq!(platform.all_names_calls.load(Ordering::SeqCst), 1);
            let _ = fonts.installed_families();
            assert_eq!(platform.all_names_calls.load(Ordering::SeqCst), 1);
        });
    }

    #[test]
    fn custom_font_skips_enumeration_and_default_probing() {
        let platform = Arc::new(CountingTextSystem::new(&["Noto Sans"]));
        let app = gpui_kit::TestAppContext::build_with_text_system(
            gpui_kit::TestDispatcher::new(0),
            None,
            platform.clone(),
        );
        app.update(|cx| {
            gpui_kit::init(cx);
            let calls_before = platform.font_id_calls.load(Ordering::SeqCst);
            let prepared = InterfaceFonts::prepare(
                &StubLocal { custom: Some(("cjk.ttc", "Noto Sans CJK JP")) },
                cx.text_system(),
            );
            InterfaceFonts::install(prepared, cx).unwrap();
            let fonts = cx.global::<InterfaceFonts>();
            assert_eq!(fonts.resolve(&Settings::default()), "Noto Sans CJK JP");
            assert_eq!(platform.all_names_calls.load(Ordering::SeqCst), 0);
            assert_eq!(platform.font_id_calls.load(Ordering::SeqCst), calls_before);
        });
    }
}
