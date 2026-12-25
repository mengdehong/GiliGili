use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};
use gpui::{App, AppContext, ElementId, Entity, RenderOnce, Task, Window};
use nsh_core::{element::EngineContext, prelude::*};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_kit::ui::{
    Palette,
    nsh_host::{DesktopTheme, desktop_image_transport, provide_desktop_theme},
};
use nsh_core::image::loader::Transport;
use ui_nsh_widgets::tokens::ControlStyle;

const UPDATE: &str = "account.content";
type Content = Arc<dyn Fn(Memo<ControlStyle>) -> View + Send + Sync>;

#[component]
fn AccountSurface() -> impl IntoElement {
    let Some(content) = engine_context::<Content>() else {
        return view();
    };
    let style = provide_desktop_theme();
    let revision = signal(0usize);
    on_host_event(UPDATE, move |_| revision.update(|r| *r = r.wrapping_add(1)));
    view().w_full().flex_none().child(dynamic(move || {
        revision.get();
        content(style)
    }))
}

pub(super) trait Scene: PartialEq + Send + Sync + 'static {
    type Event: Send + 'static;
    fn body(&self, ctx: Memo<ControlStyle>, send: impl Fn(Self::Event) + Copy + 'static) -> View;
    fn update(&self, _previous: &Self, _app: &AppView) -> bool {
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
    theme: DesktopTheme,
    density: f32,
    font: gpui::Font,
    transport: Arc<dyn Transport>,
    scale: f32,
    source: Arc<Mutex<Arc<M>>>,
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
        let transport = desktop_image_transport(cx);
        let theme = DesktopTheme::new(palette, 1.);
        let scale = ui_kit::ui::scale(window);
        let source = Arc::new(Mutex::new(self.model.clone()));
        let current = source.clone();
        let content: Content = Arc::new(move |ctx| {
            let tx = stored(tx.clone());
            let model = current.lock().unwrap_or_else(|e| e.into_inner()).clone();
            model.body(ctx, move |event| {
                tx.with(|tx| {
                    let _ = tx.try_send(event);
                });
            })
        });
        let app = cx.new(|cx| {
            let options = AppOptions {
                context: EngineContext::default().with(content),
                cache: CacheOptions::off(),
                transparent: true,
                ..Default::default()
            };
            let host = theme.view(options, window, cx).fit_content_height(window);
            host.set_ui_scale(scale, cx);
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
            theme,
            density: window.scale_factor(),
            font: window.text_style().font(),
            transport,
            scale,
            source,
            app,
            _events: events,
        }
    }
}

impl<M: Scene> RenderOnce for Surface<M> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        self.entity(window, cx)
    }
}

impl<M: Scene> Surface<M> {
    fn entity(self, window: &mut Window, cx: &mut App) -> Entity<AppView> {
        let palette = self.palette.unwrap_or_else(|| Palette::current(window, cx));
        window.with_global_id(self.id.clone(), |id, window| {
            window.with_element_state(id, |previous: Option<Mounted<M>>, window| {
                let transport = desktop_image_transport(cx);
                let scale = ui_kit::ui::scale(window);
                let previous = previous.filter(|m| {
                    m.density == window.scale_factor()
                        && m.font == window.text_style().font()
                        && Arc::ptr_eq(&transport, &m.transport)
                        && m.theme.sync(&m.app, palette, 1., cx).is_ok()
                });
                let mounted = if let Some(mut m) = previous {
                    if scale != m.scale {
                        m.app.update(cx, |app, cx| app.set_ui_scale(scale, cx));
                        m.scale = scale;
                    }
                    if m.model != self.model {
                        *m.source.lock().unwrap_or_else(|e| e.into_inner()) = self.model.clone();
                        if !self.model.update(&m.model, m.app.read(cx)) {
                            let _ =
                                m.app.read(cx).send_host_event_now(UPDATE, nsh_core::JsonValue::Null);
                        }
                        m.model = self.model;
                    }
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

#[cfg(all(test, debug_assertions))]
pub(super) fn verify_switch<M: Scene>(
    app: &mut gpui_kit::TestAppContext,
    id: &'static str,
    model: fn(bool) -> M,
    value: fn(M::Event) -> bool,
) {
    use gpui::{Focusable, Render, Context, Styled, ParentElement, div, px};
    struct Test<M: Scene> {
        checked: bool,
        model: fn(bool) -> M,
        value: fn(M::Event) -> bool,
        host: Option<Entity<AppView>>,
    }
    impl<M: Scene> Render for Test<M> {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
            let owner = cx.weak_entity();
            let host = surface("switch", (self.model)(self.checked), move |event, _, cx| {
                owner
                    .update(cx, |state, cx| {
                        state.checked = (state.value)(event);
                        cx.notify();
                    })
                    .unwrap();
            })
            .palette(Palette::DARK)
            .entity(window, cx);
            self.host = Some(host.clone());
            div().w(px(320.)).child(host)
        }
    }
    let (page, cx) = app.add_window_view(|_, _| Test { checked: false, model, value, host: None });
    cx.run_until_parked();
    let host = cx.read(|cx| page.read(cx).host.clone().unwrap());
    let target = cx.update(|_, cx| {
        let mut target = None;
        host.read(cx).visit_element_bounds(|key, bounds| {
            if key == id {
                target = Some(bounds.center());
            }
        });
        target.unwrap()
    });
    cx.simulate_click(target, Default::default());
    cx.run_until_parked();
    for expected in [true, false] {
        if !expected {
            cx.simulate_keystrokes("space");
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            let state = page.read(cx);
            assert_eq!(state.host.as_ref().unwrap().entity_id(), host.entity_id());
            assert!(host.read(cx).focus_handle(cx).is_focused(window));
            assert_eq!(state.checked, expected);
        });
    }
}
