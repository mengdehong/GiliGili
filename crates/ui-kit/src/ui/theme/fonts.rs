use std::borrow::Cow;

use app_core::backup::{CustomFont, FontChange, FontFile, LocalData};
use gpui_kit::Global;
use ui_core::preferences::Settings;

pub struct InterfaceFonts {
    default: String,
    installed: Vec<String>,
    loaded: Option<u64>,
    stored: Option<FontFile>,
}

impl Global for InterfaceFonts {}

impl InterfaceFonts {
    pub fn register(local: &dyn LocalData<Settings>, cx: &mut gpui_kit::App) -> Result<(), String> {
        let mut default = super::font_family(cx);
        let mut stored = None;
        let result = local.load_font().and_then(|font| {
            if let Some(CustomFont { file, bytes, family }) = font {
                stored = Some(file);
                cx.text_system()
                    .add_fonts(vec![Cow::Owned(bytes)])
                    .map_err(|_| "无法加载自定义字体。".to_owned())?;
                default = family;
            }
            Ok(())
        });
        cx.set_global(InterfaceFonts::new(default, stored, cx));
        result
    }

    pub fn default_family(&self) -> &str {
        &self.default
    }

    pub fn installed_families(&self) -> &[String] {
        &self.installed
    }

    pub fn stored_font(&self) -> Option<&FontFile> {
        self.stored.as_ref()
    }

    fn new(default: String, stored: Option<FontFile>, cx: &gpui_kit::App) -> Self {
        Self {
            default,
            installed: cx.text_system().all_font_names(),
            loaded: stored.as_ref().map(|file| file.content_id),
            stored,
        }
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
        settings.font_family.as_deref().filter(|name| {
            self.installed
                .binary_search_by(|family| family.as_str().cmp(name))
                .is_ok()
        })
    }

    pub fn resolve<'a>(&'a self, settings: &'a Settings) -> &'a str {
        self.selected(settings).unwrap_or(&self.default)
    }
}
