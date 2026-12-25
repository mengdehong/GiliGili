use async_channel::Sender;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, RenderOnce, Window, prelude::*};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};
use ui_kit::ui::{
    Palette,
    nsh_host::{DesktopTheme, desktop_image_transport},
};
use nsh_core::{JsonValue, element::EngineContext, image::loader::Transport};
use nsh_core::prelude::{Memo, Stored, View};
use ui_nsh_widgets::tokens::ControlStyle;

pub fn events<V: 'static, A: Send + 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    apply: fn(&mut V, A, &mut Window, &mut Context<V>),
) -> Sender<A> {
    let (send, recv) = async_channel::bounded(32);
    cx.spawn_in(window, async move |owner, cx| {
        while let Ok(action) = recv.recv().await {
            if owner
                .update_in(cx, |view, window, cx| apply(view, action, window, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    send
}

pub struct Emit<A: 'static>(Stored<Sender<A>>);
impl<A> Copy for Emit<A> {}
impl<A> Clone for Emit<A> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<A> Emit<A> {
    pub fn send(self, action: A) {
        let _ = self.0.with(|tx| tx.try_send(action));
    }
}

type Draw<M, A> = fn(&M, Memo<ControlStyle>, f32, Emit<A>) -> View;
struct Panel<M, A: 'static> {
    data: M,
    events: Sender<A>,
    draw: Draw<M, A>,
}
impl<M: PartialEq, A> PartialEq for Panel<M, A> {
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
            && self.events.same_channel(&other.events)
            && std::ptr::fn_addr_eq(self.draw, other.draw)
    }
}
type Slots = Rc<RefCell<Vec<Option<AnyElement>>>>;
struct NativeControl {
    slots: Slots,
    index: Option<usize>,
}
impl NativeComponent for NativeControl {
    fn set_prop(&mut self, key: &str, value: Option<&JsonValue>, _: &mut Window, _: &mut App) {
        if key == "index" {
            self.index = value.and_then(JsonValue::as_u64).and_then(|i| i.try_into().ok());
        }
    }
    fn render(&mut self, _: &mut Window, _: &mut App) -> Option<AnyElement> {
        self.slots.borrow_mut().get_mut(self.index?)?.take()
    }
}

type Content = Arc<dyn Fn(Memo<ControlStyle>) -> View + Send + Sync>;

mod content {
    use nsh_core::prelude::*;
    #[component]
    pub(super) fn InteractivePanel() -> impl IntoElement {
        let style = ui_kit::ui::nsh_host::provide_desktop_theme();
        view()
            .w_full()
            .flex_none()
            .child(engine_context::<super::Content>().map(|draw| draw(style)))
    }
}

struct Mounted<T> {
    model: Arc<Mutex<Arc<T>>>,
    density: f32,
    font: gpui_kit::gpui::Font,
    theme: DesktopTheme,
    app: Entity<AppView>,
    slots: Slots,
    scale: f32,
    transport: Arc<dyn Transport>,
}
struct Interactive<M: PartialEq + Send + Sync + 'static, A: Send + 'static> {
    id: ElementId,
    model: Panel<M, A>,
    palette: Palette,
    controls: Vec<AnyElement>,
}
impl<M: PartialEq + Send + Sync + 'static, A: Send + 'static> IntoElement for Interactive<M, A> {
    type Element = gpui_kit::gpui::ViewElement<Self>;
    fn into_element(self) -> Self::Element {
        Self::Element::new(self)
    }
}
impl<M: PartialEq + Send + Sync + 'static, A: Send + 'static> RenderOnce for Interactive<M, A> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 14.;
        let transport = desktop_image_transport(cx);
        let density = window.scale_factor();
        let font = window.text_style().font();
        let next = Arc::new(self.model);
        window.with_global_id(self.id, |id, window| {
            window.with_element_state(id, |old: Option<Mounted<Panel<M, A>>>, window| {
                let state = old
                    .filter(|m| {
                        m.scale == scale
                            && m.density == density
                            && m.font == font
                            && Arc::ptr_eq(&m.transport, &transport)
                            && m.theme.sync(&m.app, self.palette, scale, cx).is_ok()
                    })
                    .filter(|m| {
                        let mut model = m.model.lock().unwrap_or_else(|e| e.into_inner());
                        if *model == next {
                            return true;
                        }
                        *model = next.clone();
                        drop(model);
                        m.app.read(cx).send_host_event_now("panel", JsonValue::Null).is_ok()
                    })
                    .unwrap_or_else(|| {
                        let theme = DesktopTheme::new(self.palette, scale);
                        let model = Arc::new(Mutex::new(next));
                        let slots = Slots::default();
                        let app = cx.new(|cx| {
                            let model = model.clone();
                            let draw: Content = Arc::new(move |style| {
                                use nsh_core::prelude::*;
                                let model = model.clone();
                                let read =
                                    move || model.lock().unwrap_or_else(|e| e.into_inner()).clone();
                                let state = signal(read());
                                on_host_event("panel", move |_| state.set(read()));
                                view().w_full().child(dynamic(move || {
                                    let panel = state.get();
                                    (panel.draw)(
                                        &panel.data,
                                        style,
                                        scale,
                                        Emit(stored(panel.events.clone())),
                                    )
                                }))
                            });
                            let options = AppOptions {
                                context: EngineContext::default().with(draw),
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
                                "giligili.desktop-slot",
                                Rc::new(move |_| {
                                    Box::new(NativeControl { slots: slots.clone(), index: None })
                                }),
                            );
                            app.load(nsh_platform_gpui::App::Rust(
                                Root::of::<content::InteractivePanel>(),
                            ));
                            app
                        });
                        Mounted {
                            model,
                            theme,
                            app,
                            slots,
                            scale,
                            transport,
                            density,
                            font,
                        }
                    });
                state.slots.replace(self.controls.into_iter().map(Some).collect());
                (state.app.clone(), state)
            })
        })
    }
}

pub fn panel<M: PartialEq + Send + Sync + 'static, A: Send + 'static>(
    id: impl Into<ElementId>,
    palette: Palette,
    data: M,
    events: &Sender<A>,
    controls: Vec<AnyElement>,
    draw: Draw<M, A>,
) -> AnyElement {
    Interactive {
        id: id.into(),
        model: Panel { data, events: events.clone(), draw },
        palette,
        controls,
    }
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, TestDispatcher, div, point, px};
    use ui_nsh_widgets::favorites::DirectoryRow;

    #[test]
    fn typing_updates_the_count_without_replacing_the_focused_panel() {
        use gpui_kit::{Focusable, base::input::TextareaState, component::input::Textarea};
        struct Editor {
            field: Entity<TextareaState>,
            events: Sender<()>,
        }
        impl Render for Editor {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div().w(px(320.)).child(panel(
                    "review",
                    Palette::LIGHT,
                    self.field.read(cx).value().chars().count(),
                    &self.events,
                    vec![Textarea::new(&self.field).into_any_element()],
                    |count, _, _, _| {
                        use nsh_core::prelude::*;
                        view()
                            .w_full()
                            .child(ui_kit::ui::nsh_host::slot(0).w_full().h(px(100.)))
                            .child(text(count.to_string()).test_id("count"))
                    },
                ))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mounts = Rc::new(RefCell::new(Vec::new()));
        let seen = mounts.clone();
        let _observe = app.update(|cx| {
            cx.observe_new::<AppView>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
        });
        let (owner, cx) = app.add_window_view(|window, cx| Editor {
            field: cx.new(|cx| TextareaState::new(window, cx)),
            events: async_channel::bounded(1).0,
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            owner
                .read(cx)
                .field
                .clone()
                .update(cx, |input, cx| input.focus(window, cx))
        });
        for (part, expected) in [("你", "你"), ("好", "你好")] {
            cx.run_until_parked();
            cx.simulate_input(part);
            owner.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                assert_eq!(mounts.borrow().len(), 1);
                let field = owner.read(cx).field.read(cx);
                assert_eq!(field.value().as_str(), expected);
                assert!(field.focus_handle(cx).is_focused(window));
                let mut count = None;
                mounts.borrow()[0]
                    .upgrade()
                    .unwrap()
                    .read(cx)
                    .visit_visible_text(|id, text| {
                        if id == "count" {
                            count = Some(text.to_owned());
                        }
                    });
                assert_eq!(count, Some(expected.chars().count().to_string()));
            });
        }
    }
    #[test]
    fn native_control_and_folder_clicks_follow_the_current_model() {
        struct Directory {
            events: Sender<u64>,
            folder: u64,
            hits: Vec<u64>,
        }
        impl Render for Directory {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let native = div().id("native").size_full().on_click(cx.listener(|form, _, _, cx| {
                    form.hits.push(0);
                    cx.notify();
                }));
                div().w(px(300.)).child(panel(
                    "directory",
                    Palette::DARK,
                    self.folder,
                    &self.events,
                    vec![native.into_any_element()],
                    |&id, ctx, s, tx| {
                        use nsh_core::prelude::*;
                        let row = DirectoryRow {
                            title: format!("收藏夹 {id}"),
                            count: Some(3),
                            expanded: None,
                            selected: false,
                            enabled: true,
                        };
                        view()
                            .test_id(&format!("folder-{id}"))
                            .flex_row()
                            .child(ui_kit::ui::nsh_host::slot(0).w(px(90.)).h(px(32.)))
                            .child(row.render(ctx, 32. * s, || false, move || tx.send(id)).flex_1())
                    },
                ))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mounts = Rc::new(RefCell::new(Vec::new()));
        let seen = mounts.clone();
        let _observe = app.update(|cx| {
            cx.observe_new::<AppView>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
        });
        let (owner, cx) = app.add_window_view(|window, cx| Directory {
            folder: 1,
            hits: vec![],
            events: events(window, cx, |form: &mut Directory, event, _, _| form.hits.push(event)),
        });
        for (folder, expected) in [(1, 3), (3, 6)] {
            owner.update(cx, |state, cx| {
                state.folder = folder;
                cx.notify();
            });
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                cx.run_until_parked();
                if cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    let mut ready = false;
                    if let Some(app) = mounts.borrow().last().and_then(|app| app.upgrade()) {
                        app.read(cx).visit_element_bounds(|name, bounds| {
                            ready |= name == format!("folder-{folder}") && !bounds.is_empty();
                        });
                    }
                    ready
                }) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            for x in [32., 32., 136.] {
                cx.run_until_parked();
                cx.update(|window, cx| window.draw(cx).clear(cx));
                let center = point(px(x), px(15.));
                cx.simulate_mouse_move(center, None, Default::default());
                cx.simulate_click(center, Default::default());
            }
            while owner.update(cx, |form, _| form.hits.len()) < expected {
                cx.run_until_parked();
                cx.update(|window, cx| window.draw(cx).clear(cx));
                assert!(std::time::Instant::now() < deadline, "folder {folder}");
                std::thread::yield_now();
            }
        }
        cx.run_until_parked();
        owner.update(cx, |form, _| assert_eq!(form.hits, [0, 0, 1, 0, 0, 3]));
        assert_eq!(mounts.borrow().len(), 1);
    }
}
