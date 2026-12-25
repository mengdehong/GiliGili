use std::sync::Arc;
use async_channel::Sender;
use gpui_kit::{Focusable, App, ElementId, Entity, Window, div, prelude::*};
use nsh_core::{element::EngineContext, prelude as ns};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_kit::ui::Palette;
use ui_nsh_widgets::tokens::{UiPalette, provide_palette};

struct Scene {
    palette: UiPalette,
    build: Box<dyn Fn() -> ns::View + Send + Sync>,
}

#[ns::component]
fn Section() -> impl ns::IntoElement {
    let Some(scene) = ns::engine_context::<Scene>() else {
        return ns::view();
    };
    let palette = scene.palette;
    provide_palette(ns::computed(move || palette));
    if let Some(api) = ns::engine_context::<app_core::Application>() {
        ui_nsh_widgets::rich_text::provide_previews(move |address| load_preview(&api, address));
    }
    (scene.build)()
}

pub(super) fn palette(p: Palette) -> UiPalette {
    use ns::rgb;
    UiPalette {
        background: rgb(p.background),
        chrome: rgb(p.chrome),
        surface: rgb(p.surface),
        input: rgb(p.input),
        popover: rgb(p.popover),
        ink: rgb(p.ink),
        muted: rgb(p.muted),
        meta: rgb(p.meta),
        accent: rgb(p.accent),
        accent_hover: rgb(p.accent),
        accent_active: rgb(p.accent),
        on_accent: rgb(p.on_accent()),
        border: rgb(p.border),
        hover: rgb(p.hover),
        pressed: rgb(p.pressed),
        selection: rgb(p.selection),
        divider: rgb(p.ink),
        ..Default::default()
    }
}

type Dispatch<E> = Box<dyn Fn(E, &mut Window, &mut App)>;

struct Mounted<S> {
    state: Arc<S>,
    palette: Palette,
    app: Entity<AppView>,
}

#[derive(IntoElement)]
struct Surface<S: PartialEq + Send + Sync + 'static, E: Send + 'static> {
    id: ElementId,
    palette: Palette,
    state: S,
    build: fn(&S, Sender<E>) -> ns::View,
    handle: Dispatch<E>,
}

pub(super) fn region<S: PartialEq + Send + Sync + 'static, E: Send + 'static>(
    id: impl Into<ElementId>,
    palette: Palette,
    state: S,
    build: fn(&S, Sender<E>) -> ns::View,
    handle: impl Fn(E, &mut Window, &mut App) + 'static,
) -> gpui_kit::AnyElement {
    Surface {
        id: id.into(),
        palette,
        state,
        build,
        handle: Box::new(handle),
    }
    .into_any_element()
}

impl<S: PartialEq + Send + Sync + 'static, E: Send + 'static> gpui_kit::RenderOnce for Surface<S, E> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let app = window.with_global_id(self.id, |id, window| {
            window.with_element_state(id, |last: Option<Mounted<S>>, window| {
                let mounted = last
                    .filter(|m| m.palette == self.palette && *m.state == self.state)
                    .unwrap_or_else(|| {
                        let (send, recv) = async_channel::bounded(64);
                        let state = Arc::new(self.state);
                        let data = state.clone();
                        let colors = palette(self.palette);
                        let scene = Scene {
                            palette: colors,
                            build: Box::new(move || (self.build)(&data, send.clone())),
                        };
                        let app = cx.new(|cx| mount(scene, window, cx));
                        let focus = app.focus_handle(cx);
                        window
                            .spawn(cx, async move |cx| {
                                while let Ok(event) = recv.recv().await {
                                    if cx
                                        .update(|window, cx| {
                                            focus.focus(window, cx);
                                            (self.handle)(event, window, cx)
                                        })
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                            })
                            .detach();
                        Mounted { state, palette: self.palette, app }
                    });
                (mounted.app.clone(), mounted)
            })
        });
        div().min_w_0().w_full().flex_none().child(app)
    }
}

fn mount(scene: Scene, window: &mut Window, cx: &mut gpui_kit::Context<AppView>) -> AppView {
    let colors = scene.palette;
    let mut context = EngineContext::default().with(scene);
    if cx.has_global::<ui_core::services::Services>() {
        context = context.with(ui_core::services::application(cx));
    }
    let options = AppOptions {
        context,
        cache: CacheOptions::off(),
        transparent: true,
        ..Default::default()
    };
    let host = AppView::new(options, window, cx)
        .fit_content_height(window)
        .with_host_colors([colors.hover, colors.selection, colors.accent, colors.border]);
    let host = if cx.has_global::<ui_core::services::Services>() {
        host.with_image_transport(Arc::new(Covers(ui_core::services::application(cx))))
    } else {
        host
    };
    host.on_error(|_| eprintln!("评论组件渲染失败"));
    host.load(nsh_platform_gpui::App::Rust(Root::of::<Section>()));
    host
}

pub(super) fn editor(
    build: impl Fn() -> ns::View + Send + Sync + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::Context<AppView>,
) -> AppView {
    mount(
        Scene {
            palette: UiPalette::default(),
            build: Box::new(build),
        },
        window,
        cx,
    )
}

struct Covers(app_core::Application);

impl nsh_core::image::loader::Transport for Covers {
    fn get(&self, get: nsh_core::image::loader::Get<'_>) -> Result<nsh_core::image::Fetched, String> {
        if get.cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let bytes = self.0.catalog().cover(get.url).map_err(|_| "图片加载失败".to_owned())?;
        let len = bytes.len() as u64;
        (get.progress)(len, len);
        Ok(nsh_core::image::Fetched::new(200, Default::default(), bytes.to_vec()))
    }
}

fn load_preview(
    api: &app_core::Application,
    address: &str,
) -> Option<ui_nsh_widgets::rich_text::Preview> {
    use app_core::links::PreviewBlock;
    let url = url::Url::parse(address).ok()?;
    if !ui_kit::ui::link_preview::external(&url) {
        return None;
    }
    let page = api.links().web_preview(&url)?;
    let image = page.cover.and_then(|bytes| {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(48 * 1024 * 1024);
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        let buffer = reader.decode().ok()?.thumbnail(528, 288).into_rgba8();
        Some(nsh_core::element::ImageSrc::rgba(
            buffer.width(),
            buffer.height(),
            buffer.into_raw(),
        ))
    });
    let summary = page.description.or(page.detail).or_else(|| {
        page.blocks.into_iter().find_map(|block| match block {
            PreviewBlock::Paragraph(s) | PreviewBlock::Quote(s) | PreviewBlock::Heading(s) => Some(s),
            PreviewBlock::Image => None,
        })
    });
    Some(ui_nsh_widgets::rich_text::Preview { title: page.title, summary, image })
}
