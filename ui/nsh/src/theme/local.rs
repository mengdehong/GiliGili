use super::tokens;
use crate::Task;
use nsh_client::{
    Client,
    preferences::{
        Preferences,
        appearance::{Backdrop, Picture},
    },
};
use nsh_core::{
    ResizeMode,
    element::{FONT_SANS, ImageSrc, Tokens},
    prelude::*,
};

#[derive(Clone, Copy)]
struct Personal {
    font: Signal<String>,
    original: Stored<Tokens>,
    pending_font: Stored<Option<String>>,
    font_bytes: Stored<usize>,
    pending: Stored<Option<ImageSrc>>,
    image: Signal<Option<ImageSrc>>,
    backdrop: Memo<Backdrop>,
    preview: Signal<Option<Backdrop>>,
    failed: Signal<bool>,
}

impl Personal {
    fn apply(self, family: Option<String>) {
        let mut base = self.original.get();
        if let Some(name) = family.as_ref() {
            base.set_font(FONT_SANS, name.as_str());
        }
        set_tokens(base);
        self.font.set(family.unwrap_or_else(|| "系统默认".into()));
    }

    async fn register(self, bytes: Vec<u8>) -> Result<String, &'static str> {
        let size = self.font_bytes.get().saturating_add(bytes.len());
        if size > 72 * 1024 * 1024 {
            return Err("本次已导入多个字体，请重启后再试。");
        }
        let family = register_font(bytes)
            .await
            .map_err(|_| "无法使用此字体，请选择其他文件。")?;
        self.font_bytes.replace(size);
        Ok(family)
    }
}

pub(crate) fn install(client: Client, prefs: Signal<Preferences>) {
    let preview = signal(None);
    let personal = Personal {
        font: signal("系统默认".into()),
        original: stored((*nsh_core::element::tokens()).clone()),
        pending_font: stored(None),
        font_bytes: stored(0),
        pending: stored(None),
        image: signal(None),
        preview,
        backdrop: computed(move || {
            preview
                .get()
                .unwrap_or_else(|| prefs.with(|p| p.appearance.backdrop))
        }),
        failed: signal(false),
    };
    provide_context(personal);
    let font_task = Task::new();
    let font = computed(move || prefs.with(|p| p.visuals.font()));
    let fonts = client.clone();
    effect(move || {
        font_task.cancel();
        if let Some(slot) = font.get() {
            if let Some(name) = personal.pending_font.replace(None) {
                personal.apply(Some(name));
                return;
            }
            let client = fonts.clone();
            personal.font.set("正在加载…".into());
            font_task.start(async move {
                let family = match client.font_bytes(slot).await {
                    Ok(data) => personal.register(data).await.ok(),
                    Err(_) => None,
                };
                let failed = family.is_none();
                personal.apply(family);
                if failed {
                    personal.font.set("加载失败，使用系统字体".into());
                }
            });
        } else if personal.font.get_untracked() != "系统默认" {
            personal.apply(None);
        }
    });
    let read = Task::new();
    let wallpaper = computed(move || prefs.with(|p| p.visuals.wallpaper()));
    effect(move || {
        read.cancel();
        personal.failed.set(false);
        let Some(slot) = wallpaper.get() else {
            personal.image.set(None);
            return;
        };
        if let Some(next) = personal.pending.replace(None) {
            personal.image.set(Some(next));
            return;
        }
        let client = client.clone();
        read.start(async move {
            match client.wallpaper(slot).await {
                Ok(picture) => personal.image.set(Some(source(picture))),
                Err(_) => {
                    personal.image.set(None);
                    personal.failed.set(true);
                }
            }
        });
    });
}

fn source(picture: Picture) -> ImageSrc {
    ImageSrc::rgba(picture.width, picture.height, picture.pixels)
}

pub(crate) async fn register(data: Vec<u8>) -> Result<String, &'static str> {
    let personal = use_context::<Personal>().ok_or("当前无法导入字体")?;
    personal.register(data).await
}

pub(crate) fn prepare_font(name: String) {
    if let Some(personal) = use_context::<Personal>() {
        personal.pending_font.replace(Some(name));
    }
}

pub(crate) fn prepare_wallpaper(picture: Picture) {
    if let Some(personal) = use_context::<Personal>() {
        personal.pending.replace(Some(source(picture)));
    }
}

pub(crate) fn font_name() -> String {
    use_context::<Personal>().map_or_else(|| "系统默认".into(), |p| p.font.get())
}

pub(crate) fn wallpaper_error() -> bool {
    use_context::<Personal>().is_some_and(|p| p.failed.get())
}

pub(crate) fn preview_backdrop(value: Backdrop) {
    if let Some(p) = use_context::<Personal>() {
        p.preview.set(Some(value));
        cleanup(move || p.preview.set(None));
    }
}

pub(crate) fn backdrop() -> Option<Backdrop> {
    let p = use_context::<Personal>()?;
    p.image.with(Option::is_some).then(|| p.backdrop.get())
}

pub(crate) fn thumbnail() -> impl IntoElement {
    let active = use_context::<Personal>();
    dynamic(move || {
        Some(
            view()
                .w(px(52.))
                .h(px(32.))
                .rounded(px(6.))
                .overflow_hidden()
                .child(
                    image(active?.image.get()?)
                        .size_full()
                        .object_fit(ResizeMode::Cover),
                ),
        )
    })
}

pub(crate) fn wallpaper() -> impl IntoElement {
    wallpaper_hidden(|| false)
}

pub(crate) fn wallpaper_hidden(hidden: impl Fn() -> bool + Copy + 'static) -> impl IntoElement {
    let active = use_context::<Personal>();
    let blur = computed(move || active.map_or(0, |p| p.backdrop.get().blur));
    dynamic(move || {
        let p = active?;
        let src = p.image.get()?;
        let blur = blur.get();
        Some(
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .accessibility_elements_hidden(true)
                .style_when(hidden, |s| s.invisible())
                .overflow_hidden()
                .child(
                    image(src)
                        .test_id("wallpaper-image")
                        .size_full()
                        .object_fit(ResizeMode::Cover)
                        .blur_radius(px(f32::from(blur)))
                        .fade_duration(0.),
                )
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .bg(move || {
                            tokens::BG
                                .rgba()
                                .opacity(f32::from(p.backdrop.get().mask) / 100.)
                        })
                        .test_id("wallpaper-mask"),
                ),
        )
    })
}
