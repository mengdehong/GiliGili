use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use app_core::{Application, accounts::Purpose};
use gpui::{App, AnyElement, Context, Entity, Window, AppContext, IntoElement, ParentElement, Styled};
use nsh_core::{
    JsonValue, Rgba,
    color::rgb,
    element::{View, EngineContext},
    image::{
        Fetched,
        loader::{Get, Transport, MAX_BYTES},
    },
};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};
use ui_core::{
    accounts::AccountChanges,
    design::{
        self,
        theme::{Accent, shade},
    },
    services,
};
use ui_nsh_widgets::tokens::{ControlStyle, ControlRadii, ControlScale, TypeScale, UiPalette};
use crate::ui::Palette;

struct Images(Option<Application>);

impl Transport for Images {
    fn get(&self, get: Get<'_>) -> Result<Fetched, String> {
        let check = || {
            if get.cancelled.load(Ordering::Acquire) {
                Err("image cancelled".to_owned())
            } else {
                Ok(())
            }
        };
        check()?;
        let app = self.0.as_ref().ok_or("image service unavailable")?;
        let bytes = app
            .catalog()
            .original_cover(get.url)
            .map_err(|_| "desktop image unavailable")?;
        check()?;
        let size = bytes.len() as u64;
        if size > MAX_BYTES {
            return Err("desktop image too large".into());
        }
        (get.progress)(size, size);
        Ok(Fetched::new(200, Default::default(), bytes.to_vec()))
    }
}

struct ImageScope {
    revisions: [u64; Purpose::ALL.len()],
    available: bool,
    transport: Arc<dyn Transport>,
}
impl gpui::Global for ImageScope {}

pub fn desktop_image_transport(cx: &mut App) -> Arc<dyn Transport> {
    let revisions = Purpose::ALL.map(|purpose| AccountChanges::revision(cx, purpose));
    let available = cx.has_global::<services::Services>();
    if let Some(scope) = cx.try_global::<ImageScope>()
        && scope.revisions == revisions
        && scope.available == available
    {
        return scope.transport.clone();
    }
    let app = available.then(|| services::application(cx));
    let transport: Arc<dyn Transport> = Arc::new(Images(app));
    cx.set_global(ImageScope { revisions, available, transport: transport.clone() });
    transport
}

fn rgba(c: gpui::Rgba) -> Rgba {
    Rgba { r: c.r, g: c.g, b: c.b, a: c.a }
}

pub fn palette_to_nsh(p: &Palette, _scale: f32) -> UiPalette {
    let primary = p.primary_fill();
    let toward = if p.follows_wallpaper() {
        p.ink
    } else if p.is_dark() {
        0xffffff
    } else {
        0
    };
    let (hover, active) = [Accent::Blue, Accent::Jade]
        .into_iter()
        .map(|a| a.colors(p.is_dark()))
        .find(|a| a.fill == primary && !p.follows_wallpaper())
        .map_or_else(
            || (shade(primary, toward, 10), shade(primary, toward, 18)),
            |a| (a.hover, a.active),
        );
    UiPalette {
        background: rgb(p.background),
        chrome: rgba(p.navigation_fill()),
        popover: rgb(p.popover),
        surface: rgba(p.surface_fill()),
        input: rgb(p.input),
        ink: rgb(p.panel_ink()),
        muted: rgb(p.panel_muted()),
        meta: rgb(p.meta),
        border: rgba(p.panel_border()),
        hover: rgba(p.hover_fill()),
        pressed: rgba(p.pressed_fill()),
        accent: rgb(primary),
        player_accent: rgb(p.player().accent),
        accent_hover: rgb(hover),
        accent_active: rgb(active),
        selection: rgba(p.selection_fill()),
        on_accent: rgb(p.on_accent()),
        divider: rgb(if p.is_dark() { 0xffffff } else { 0 }),
        danger: rgb(p.danger.ink),
        danger_tint: rgb(p.danger.tint),
        warning: rgb(p.warning.ink),
        warning_tint: rgb(p.warning.tint),
        info_tint: rgb(p.info.tint),
    }
}

pub fn control_style_from_desktop(_palette: &Palette, s: f32) -> ControlStyle {
    ControlStyle {
        radii: ControlRadii { small: 4. * s, medium: 6. * s },
        typography: TypeScale {
            page_title: 18. * s,
            section: 16. * s,
            card_title: design::CARD_TITLE * s,
            body: 14. * s,
            label: design::TAB_FONT * s,
            meta: 12. * s,
            badge: 11. * s,
        },
        scale: ControlScale {
            button: design::TOOLBAR_BUTTON * s,
            icon: 16. * s,
            pill_height: design::TAB_HEIGHT * s,
            tab_height: design::TAB_HEIGHT * s,
            focus_border: 2. * s,
        },
        sheet_row_height: 32. * s,
        ..Default::default()
    }
}

pub fn host_colors(p: &Palette) -> [Rgba; 23] {
    let t = palette_to_nsh(p, 1.);
    [
        t.background,
        t.chrome,
        t.popover,
        t.surface,
        t.input,
        t.ink,
        t.muted,
        t.meta,
        t.border,
        t.hover,
        t.pressed,
        t.accent,
        t.player_accent,
        t.accent_hover,
        t.accent_active,
        t.selection,
        t.on_accent,
        t.divider,
        t.danger,
        t.danger_tint,
        t.warning,
        t.warning_tint,
        t.info_tint,
    ]
}

const THEME: &str = "giligili.desktop-theme";

#[derive(Clone)]
pub struct DesktopTheme(Arc<Mutex<(Palette, f32)>>);

impl DesktopTheme {
    pub fn new(palette: Palette, scale: f32) -> Self {
        Self(Arc::new(Mutex::new((palette, scale))))
    }

    fn read(&self) -> (Palette, f32) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn view(
        &self,
        mut options: AppOptions,
        window: &mut Window,
        cx: &mut Context<AppView>,
    ) -> AppView {
        options.context = options.context.with(self.clone());
        let transport = desktop_image_transport(cx);
        AppView::new(options, window, cx)
            .with_host_colors(host_colors(&self.read().0))
            .with_image_transport(transport)
    }

    pub fn sync(
        &self,
        app: &Entity<AppView>,
        palette: Palette,
        scale: f32,
        cx: &mut App,
    ) -> Result<(), String> {
        if self.read() == (palette, scale) {
            return Ok(());
        }
        let old =
            std::mem::replace(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()), (palette, scale));
        let result = app.update(cx, |app, cx| {
            app.send_host_event_now(THEME, JsonValue::Null)?;
            app.set_host_colors(host_colors(&palette), cx);
            Ok(())
        });
        if result.is_err() {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = old;
        }
        result
    }
}

pub fn desktop_scale() -> f32 {
    nsh_core::prelude::engine_context::<DesktopTheme>().map_or(1., |theme| theme.read().1)
}

pub fn provide_desktop_theme() -> nsh_core::prelude::Memo<ControlStyle> {
    use nsh_core::prelude::*;
    let theme = engine_context::<DesktopTheme>();
    let current = signal(theme.as_ref().map_or((Palette::DARK, 1.), |t| t.read()));
    if let Some(theme) = theme {
        on_host_event(THEME, move |_| current.set(theme.read()));
    }
    provide_context(current);
    ui_nsh_widgets::tokens::provide_palette(computed(move || {
        current.with(|(p, s)| palette_to_nsh(p, *s))
    }));
    computed(move || current.with(|(p, s)| control_style_from_desktop(p, *s)))
}

pub fn desktop_palette() -> Palette {
    use nsh_core::prelude::*;
    use_context::<Signal<(Palette, f32)>>().map_or(Palette::DARK, |current| current.get().0)
}

const HOVER: &str = "giligili.desktop-hover";
#[derive(Clone, Copy)]
struct Hover(nsh_core::prelude::Signal<bool>);

pub fn hovered() -> nsh_core::prelude::Signal<bool> {
    use nsh_core::prelude::*;
    use_context::<Hover>().map_or_else(|| signal(false), |h| h.0)
}

const UPDATE: &str = "giligili.desktop-content";
const SLOT: &str = "giligili.desktop-slot";
struct Placement {
    namespace: gpui::GlobalElementId,
    bounds: gpui::Bounds<gpui::Pixels>,
    item: Rc<RefCell<Option<AnyElement>>>,
}
impl Placement {
    fn prepaint(&self, item: &mut AnyElement, depth: usize, window: &mut Window, cx: &mut App) {
        if let Some(id) = self.namespace.get(depth) {
            window
                .with_element_namespace(id.clone(), |window| self.prepaint(item, depth + 1, window, cx));
        } else {
            item.prepaint_as_root(
                self.bounds.origin,
                self.bounds.size.map(gpui::AvailableSpace::Definite),
                window,
                cx,
            );
        }
    }
}

type Slots = Rc<RefCell<Vec<Option<Placement>>>>;
struct Slot {
    index: Option<usize>,
    slots: Slots,
}

impl NativeComponent for Slot {
    fn takes_pointer(&self) -> bool {
        false
    }
    fn set_prop(&mut self, key: &str, value: Option<&JsonValue>, _: &mut Window, _: &mut App) {
        if key == "index" {
            self.index = value.and_then(JsonValue::as_u64).and_then(|n| n.try_into().ok());
        }
    }
    fn render_in(
        &mut self,
        bounds: gpui::Bounds<gpui::Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<AnyElement> {
        let index = self.index?;
        let item = Rc::new(RefCell::new(None::<AnyElement>));
        let slots = self.slots.clone();
        let target = item.clone();
        Some(
            gpui::canvas(
                move |_, window, _| {
                    let namespace =
                        window.with_global_id(("desktop-slot", index).into(), |id, _| id.clone());
                    if let Some(slot) = slots.borrow_mut().get_mut(index) {
                        *slot = Some(Placement { bounds, namespace, item: target });
                    }
                },
                move |_, _, window, cx| {
                    if let Some(mut element) = item.take() {
                        window.with_element_namespace(("desktop-slot", index), |window| {
                            element.paint(window, cx)
                        });
                    }
                },
            )
            .size_full()
            .into_any_element(),
        )
    }
}

pub fn slot(index: usize) -> nsh_core::element::NativeView {
    nsh_core::element::native(SLOT).prop("index", JsonValue::from(index))
}

pub trait Widget: PartialEq + Send + Sync + 'static {
    fn measure_slots(&mut self, _: &mut [AnyElement], _: &mut Window, _: &mut App) {}

    fn tracks_hover(&self) -> bool {
        false
    }

    fn render(&self) -> View;
}

type Draw = Arc<dyn Fn() -> View + Send + Sync>;
#[derive(Clone)]
struct Content(Arc<Mutex<Draw>>);
impl Content {
    fn read(&self) -> Draw {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

mod root {
    use nsh_core::prelude::*;
    #[component]
    pub(super) fn Embedded() -> impl IntoElement {
        super::provide_desktop_theme();
        let Some(content) = engine_context::<super::Content>() else {
            return view();
        };
        let hover = signal(false);
        provide_context(super::Hover(hover));
        on_host_event(super::HOVER, move |value| hover.set(value.as_bool().unwrap_or_default()));
        let revision = signal(0usize);
        on_host_event(super::UPDATE, move |_| revision.update(|r| *r = r.wrapping_add(1)));
        view().w_full().flex_none().child(dynamic(move || {
            revision.get();
            content.read()()
        }))
    }
}

struct Mounted<T> {
    app: Entity<AppView>,
    model: Arc<T>,
    content: Content,
    theme: DesktopTheme,
    slots: Slots,
    transport: Arc<dyn Transport>,
    density: f32,
    scale: f32,
    font: gpui::Font,
}

#[derive(IntoElement)]
struct SlotItem {
    content: AnyElement,
    measured: Rc<Cell<bool>>,
}

impl gpui::RenderOnce for SlotItem {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.measured.set(true);
        gpui::div().size_full().child(self.content)
    }
}

fn embedded<T: Widget>(
    id: impl Into<gpui::ElementId>,
    mut model: T,
    palette: Palette,
    items: Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Projection {
    let (mut items, measured): (Vec<_>, Vec<_>) = items
        .into_iter()
        .map(|content| {
            let measured = Rc::new(Cell::new(false));
            let item = SlotItem { content, measured: measured.clone() };
            (item.into_any_element(), measured)
        })
        .unzip();
    model.measure_slots(&mut items, window, cx);
    let scale = crate::ui::scale(window);
    let transport = desktop_image_transport(cx);
    let density = window.scale_factor();
    let font = window.text_style().font();
    window.with_global_id(id.into(), |key, window| {
        window.with_element_state(key, |previous: Option<Mounted<T>>, window| {
            let previous = previous.filter(|m| {
                m.density == density
                    && m.scale == scale
                    && m.font == font
                    && Arc::ptr_eq(&m.transport, &transport)
                    && m.theme.sync(&m.app, palette, scale, cx).is_ok()
            });
            let model = Arc::new(model);
            let draw = || {
                let model = model.clone();
                Arc::new(move || model.render()) as Draw
            };
            let mounted = previous
                .and_then(|mut m| {
                    if m.model != model {
                        m.model = model.clone();
                        *m.content.0.lock().unwrap_or_else(|e| e.into_inner()) = draw();
                        m.app.read(cx).send_host_event(UPDATE, JsonValue::Null).ok()?;
                    }
                    Some(m)
                })
                .unwrap_or_else(|| {
                    let slots = Slots::default();
                    let content = Content(Arc::new(Mutex::new(draw())));
                    let theme = DesktopTheme::new(palette, scale);
                    let app = cx.new(|cx| {
                        let options = AppOptions {
                            context: EngineContext::default().with(content.clone()),
                            cache: CacheOptions::off(),
                            transparent: true,
                            ..Default::default()
                        };
                        let app = theme
                            .view(options, window, cx)
                            .fit_content_height(window)
                            .overflow_visible();
                        let slots = slots.clone();
                        app.register_component(
                            SLOT,
                            Rc::new(move |_| Box::new(Slot { slots: slots.clone(), index: None })),
                        );
                        app.on_error(|_| eprintln!("NSH 嵌入组件渲染失败"));
                        app.load(nsh_platform_gpui::App::Rust(Root::of::<root::Embedded>()));
                        app
                    });
                    Mounted {
                        app,
                        model: model.clone(),
                        content,
                        theme,
                        slots,
                        transport,
                        density,
                        scale,
                        font,
                    }
                });
            mounted.slots.replace((0..items.len()).map(|_| None).collect());
            (
                Projection {
                    entity: mounted.app.clone(),
                    app: mounted.app.clone().into_any_element(),
                    slots: mounted.slots.clone(),
                    items: items
                        .into_iter()
                        .zip(measured)
                        .map(|(item, measured)| (item, measured.get()))
                        .collect(),
                    foreground: Vec::new(),
                    interactive: false,
                },
                mounted,
            )
        })
    })
}

struct Projection {
    entity: Entity<AppView>,
    app: AnyElement,
    slots: Slots,
    items: Vec<(AnyElement, bool)>,
    foreground: Vec<(usize, AnyElement)>,
    interactive: bool,
}

impl gpui::Element for Projection {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.app.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.interactive {
            self.app.prepaint(window, cx);
        } else {
            window.with_content_mask(Some(gpui::ContentMask { bounds: Default::default() }), |window| {
                self.app.prepaint(window, cx)
            });
        }
        if self.items.is_empty() {
            return;
        }
        let depth = window.with_global_id(SLOT.into(), |id, _| id.len() - 1);
        for (i, ((mut item, measured), placement)) in
            self.items.drain(..).zip(self.slots.take()).enumerate()
        {
            let Some(placement) = placement.filter(|p| !p.bounds.is_empty()) else {
                continue;
            };
            if self.interactive {
                window.insert_hitbox(placement.bounds, gpui::HitboxBehavior::BlockMouseExceptScroll);
            }
            if measured {
                window.with_element_namespace(("desktop-slot", i), |window| {
                    placement.prepaint(&mut item, placement.namespace.len(), window, cx);
                });
                self.foreground.push((i, item));
            } else {
                placement.prepaint(&mut item, depth, window, cx);
                placement.item.replace(Some(item));
            }
        }
    }
    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.app.paint(window, cx);
        for (i, item) in &mut self.foreground {
            window.with_element_namespace(("desktop-slot", *i), |window| item.paint(window, cx));
        }
    }
}

pub use nsh_core;
pub use ui_nsh_widgets as widgets;

#[derive(IntoElement)]
pub struct Interactive<T: Widget> {
    pub id: gpui::ElementId,
    pub model: T,
    pub palette: Palette,
    pub slots: Vec<AnyElement>,
}

impl<T: Widget> gpui::RenderOnce for Interactive<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut panel = embedded(self.id, self.model, self.palette, self.slots, window, cx);
        panel.interactive = true;
        panel
    }
}

#[derive(IntoElement)]
pub struct Surface<T: Widget> {
    pub id: gpui::ElementId,
    pub model: T,
    pub palette: Palette,
    pub slots: Vec<AnyElement>,
}
impl<T: Widget> gpui::RenderOnce for Surface<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::{InteractiveElement, StatefulInteractiveElement};
        let track = self.model.tracks_hover();
        let content = embedded(self.id, self.model, self.palette, self.slots, window, cx);
        if !track {
            return content.into_any_element();
        }
        let entity = content.entity.clone();
        gpui::div()
            .id(("desktop-surface", entity.entity_id()))
            .w_full()
            .on_hover(move |hover, _, cx| {
                let _ = entity.read(cx).send_host_event(HOVER, JsonValue::Bool(*hover));
            })
            .child(content)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher};

    #[derive(PartialEq)]
    struct Fixture;

    impl Widget for Fixture {
        fn render(&self) -> View {
            use nsh_core::prelude::*;
            view()
                .w_full()
                .h(px(64.))
                .bg(ui_nsh_widgets::tokens::SURFACE)
                .child(slot(0).w(px(120.)).h(px(56.)))
                .child(view().absolute().size(px(16.)).bg(rgb(0x123456)))
        }
    }

    #[test]
    fn live_theme_and_slot_updates_preserve_the_host_and_pointer_targets() {
        use gpui_kit::{InteractiveElement, StatefulInteractiveElement, Render, point, px};
        struct Test {
            palette: Palette,
            clicks: usize,
            id: Option<gpui::EntityId>,
        }
        impl Render for Test {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let button =
                    gpui::div()
                        .id("inside")
                        .bg(gpui::rgb(0x654321))
                        .size_full()
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.clicks += 1;
                            cx.stop_propagation();
                        }));
                let content = embedded(
                    "fixture",
                    Fixture,
                    self.palette,
                    vec![button.into_any_element()],
                    window,
                    cx,
                );
                let id = content.entity.entity_id();
                assert_eq!(*self.id.get_or_insert(id), id);
                gpui::div()
                    .id("outside")
                    .w(px(300.))
                    .child(content)
                    .on_click(cx.listener(|state, _, _, _| state.clicks += 10))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (entity, cx) =
            app.add_window_view(|_, _| Test { palette: Palette::LIGHT, clicks: 0, id: None });
        for palette in [Palette::LIGHT, Palette::DARK] {
            entity.update(cx, |state, cx| {
                state.palette = palette;
                cx.notify()
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let quads = window.painted_quads();
                let order =
                    |color: gpui::Rgba| quads.iter().position(|q| q.background == color.into()).unwrap();
                assert!(order(palette.surface_fill()) < order(gpui::rgb(0x654321)));
                assert!(order(gpui::rgb(0x654321)) < order(gpui::rgb(0x123456)));
            });
            cx.simulate_click(point(px(40.), px(24.)), Default::default());
            cx.simulate_click(point(px(180.), px(24.)), Default::default());
            entity.update(cx, |state, _| {
                assert_eq!(state.clicks, 11);
                state.clicks = 0;
            });
        }
    }

    #[test]
    fn an_unhandled_secondary_press_opens_the_outer_gpui_menu() {
        use gpui_kit::{Render, component::menu::ContextMenuExt, point, px};
        use std::cell::Cell;

        struct Test(Rc<Cell<bool>>);
        impl Render for Test {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let opened = self.0.clone();
                gpui::div()
                    .w(px(300.))
                    .child(Interactive {
                        id: "interactive".into(),
                        model: Fixture,
                        palette: Palette::LIGHT,
                        slots: vec![],
                    })
                    .context_menu(move |menu, _, _| {
                        opened.set(true);
                        menu
                    })
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let opened = Rc::new(Cell::new(false));
        let (_, cx) = app.add_window_view(|_, _| Test(opened.clone()));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let position = point(px(180.), px(24.));
        cx.simulate_mouse_move(position, None, Default::default());
        cx.simulate_event(gpui::MouseDownEvent {
            position,
            button: gpui::MouseButton::Right,
            click_count: 1,
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(opened.get());
    }

    #[test]
    fn interactive_clicks_use_the_latest_model_without_replacing_the_app() {
        use gpui_kit::{Render, point, px};
        use std::sync::atomic::AtomicUsize;
        #[derive(Clone)]
        struct Toggle(usize, Arc<AtomicUsize>);
        impl PartialEq for Toggle {
            fn eq(&self, other: &Self) -> bool {
                self.0 == other.0 && Arc::ptr_eq(&self.1, &other.1)
            }
        }
        impl Widget for Toggle {
            fn render(&self) -> View {
                use nsh_core::prelude::*;
                let Self(value, output) = self.clone();
                view().w_full().h(px(40.)).on_press(move || {
                    output.store(value, Ordering::Release);
                })
            }
        }
        struct Test(Toggle, Option<gpui::EntityId>);
        impl Render for Test {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let mut panel = embedded("toggle", self.0.clone(), Palette::LIGHT, vec![], window, cx);
                panel.interactive = true;
                let id = panel.entity.entity_id();
                assert_eq!(*self.1.get_or_insert(id), id);
                panel
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let output = Arc::new(AtomicUsize::new(0));
        let (entity, cx) = app.add_window_view(|_, _| Test(Toggle(1, output.clone()), None));
        for value in 1..=3 {
            entity.update(cx, |state, cx| {
                state.0.0 = value;
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let at = point(px(24.), px(20.));
            cx.simulate_mouse_move(at, None, Default::default());
            cx.simulate_click(at, Default::default());
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
            assert_eq!(output.load(Ordering::Acquire), value);
        }
    }

    #[test]
    fn images_share_only_the_same_account_generation() {
        let app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(|cx| {
            let first = desktop_image_transport(cx);
            assert!(Arc::ptr_eq(&first, &desktop_image_transport(cx)));
            AccountChanges::notify(cx, Some(Purpose::Recommendations));
            assert!(!Arc::ptr_eq(&first, &desktop_image_transport(cx)));
        });
    }

    #[test]
    fn wallpaper_keeps_unrounded_host_alpha_and_readable_panel_colors() {
        let p = Palette::DARK.with_wallpaper(Default::default(), gpui::rgb(0xabcdef));
        let t = palette_to_nsh(&p, 1.);
        assert_eq!(t.hover, rgba(p.hover_fill()));
        assert_eq!(t.surface.a, p.interface_alpha());
        assert_eq!(t.ink, rgb(p.panel_ink()));
        assert!(host_colors(&p).contains(&t.selection));
        assert_eq!(control_style_from_desktop(&p, 1.5).typography.body, 21.);
    }
}
