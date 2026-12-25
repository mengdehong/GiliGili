use std::{
    cell::RefCell,
    rc::Rc,
    num::NonZeroU16,
    sync::{Arc, atomic::Ordering},
};

use gpui::{App, AppContext, ElementId, Entity, RenderOnce, Task, Window};
use nsh_core::{
    element::EngineContext,
    image::{
        Fetched,
        loader::{Get, Transport},
    },
    prelude::*,
};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_core::services::application;
use ui_kit::ui::Palette;
use ui_nsh_widgets::tokens::{self, ControlStyle, UiPalette};

struct Avatars(app_core::Application);

impl Transport for Avatars {
    fn get(&self, get: Get<'_>) -> Result<Fetched, String> {
        if get.cancelled.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        let catalog = self.0.catalog();
        let width = NonZeroU16::new(96).unwrap_or(NonZeroU16::MIN);
        let data = catalog
            .width_cover(get.url, width)
            .or_else(|_| catalog.original_cover(get.url))
            .map_err(|_| "无法读取头像".to_string())?;
        Ok(Fetched::new(200, Default::default(), data.to_vec()))
    }
}

type Content = Arc<dyn Fn(Memo<ControlStyle>) -> View + Send + Sync>;

#[component]
fn AccountSurface() -> impl IntoElement {
    let Some(content) = engine_context::<Content>() else {
        return view();
    };
    let Some(palette) = engine_context::<UiPalette>() else {
        return view();
    };
    tokens::provide_palette(computed(move || *palette));
    let style = computed(|| {
        let mut style = ControlStyle { sheet_row_height: 42., ..Default::default() };
        style.typography.label = 13.;
        style.typography.body = 14.;
        style.scale.pill_height = 30.;
        style.scale.tab_height = 38.;
        style
    });
    content(style)
}

fn colors(p: Palette) -> UiPalette {
    UiPalette {
        background: rgb(p.background),
        chrome: rgb(p.chrome),
        popover: rgb(p.popover),
        surface: rgb(p.surface).opacity(p.interface_alpha()),
        input: rgb(p.input),
        ink: rgb(p.ink),
        muted: rgb(p.muted),
        meta: rgb(p.meta),
        border: rgb(p.border),
        hover: rgb(p.hover),
        pressed: rgb(p.pressed),
        accent: rgb(p.accent),
        accent_hover: rgb(p.focus_ring()),
        accent_active: rgb(p.primary_fill()),
        selection: rgb(p.selection),
        on_accent: rgb(p.on_accent()),
        divider: rgb(p.ink),
        danger: rgb(p.danger.ink),
        danger_tint: rgb(p.danger.tint),
        warning: rgb(p.warning.ink),
        warning_tint: rgb(p.warning.tint),
        info_tint: rgb(p.info.tint),
        player_accent: rgb(p.accent),
    }
}

pub(super) trait Scene: PartialEq + Send + Sync + 'static {
    type Event: Send + 'static;
    fn body(&self, ctx: Memo<ControlStyle>, send: impl Fn(Self::Event) + Copy + 'static) -> View;
    fn update(&self, _previous: &Self, _app: &AppView) -> bool {
        false
    }
    fn avatars(&self) -> bool {
        false
    }
}

type Handler<T> = Box<dyn Fn(T, &mut Window, &mut App)>;

#[derive(gpui::IntoElement)]
pub(super) struct Surface<M: Scene> {
    id: ElementId,
    model: Arc<M>,
    palette: Option<Palette>,
    action: Handler<M::Event>,
}

pub(super) fn surface<M: Scene>(
    id: impl Into<ElementId>,
    model: M,
    action: impl Fn(M::Event, &mut Window, &mut App) + 'static,
) -> Surface<M> {
    Surface {
        id: id.into(),
        model: Arc::new(model),
        palette: None,
        action: Box::new(action),
    }
}

pub(super) struct Mounted<M: Scene> {
    action: Rc<RefCell<Handler<M::Event>>>,
    model: Arc<M>,
    palette: Palette,
    pub(super) app: Entity<AppView>,
    _events: Task<()>,
}

impl<M: Scene> Surface<M> {
    pub fn palette(mut self, p: Palette) -> Self {
        self.palette = Some(p);
        self
    }
    pub(super) fn mount(self, palette: Palette, window: &mut Window, cx: &mut App) -> Mounted<M> {
        let (tx, rx) = async_channel::bounded(16);
        let model = self.model.clone();
        let content: Content = Arc::new(move |ctx| {
            let tx = stored(tx.clone());
            model.body(ctx, move |event| {
                tx.with(|tx| {
                    let _ = tx.try_send(event);
                });
            })
        });
        let transport = self.model.avatars().then(|| Arc::new(Avatars(application(cx))));
        let app = cx.new(|cx| {
            let colors = colors(palette);
            let options = AppOptions {
                context: EngineContext::default().with(content).with(colors),
                cache: CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let host = AppView::new(options, window, cx)
                .fit_content_height(window)
                .with_host_colors([colors.surface, colors.hover, colors.selection]);
            let host = if let Some(transport) = transport {
                host.with_image_transport(transport)
            } else {
                host
            };
            host.on_error(|_| eprintln!("账号区域的 NSH 应用发生错误"));
            host.load(nsh_platform_gpui::App::Rust(Root::of::<AccountSurface>()));
            host
        });
        let action = Rc::new(RefCell::new(self.action));
        let dispatch = action.clone();
        let events = window.spawn(cx, async move |cx| {
            while let Ok(event) = rx.recv().await {
                if cx.update(|window, cx| dispatch.borrow()(event, window, cx)).is_err() {
                    break;
                }
            }
        });
        Mounted {
            action,
            model: self.model,
            palette,
            app,
            _events: events,
        }
    }
}

impl<M: Scene> RenderOnce for Surface<M> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let palette = self.palette.unwrap_or_else(|| Palette::current(window, cx));
        window.with_global_id(self.id.clone(), |id, window| {
            window.with_element_state(id, |last: Option<Mounted<M>>, window| {
                let mounted = if let Some(mut m) = last.filter(|m| {
                    m.palette == palette
                        && (m.model == self.model || self.model.update(&m.model, m.app.read(cx)))
                }) {
                    m.model = self.model;
                    *m.action.borrow_mut() = self.action;
                    m
                } else {
                    self.mount(palette, window, cx)
                };
                (mounted.app.clone(), mounted)
            })
        })
    }
}
