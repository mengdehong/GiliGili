use async_channel::Sender;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, RenderOnce, Window, prelude::*};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, NativeComponent, Root};
use ui_kit::ui::nsh_host::{DesktopTheme, desktop_image_transport};
use nsh_core::{JsonValue, element::EngineContext, image::loader::Transport};
use nsh_core::prelude::{Memo, Stored, View, computed, stored};
use ui_kit::ui::{
    Palette,
    nsh_host::{Widget, desktop_scale},
};
use ui_nsh_widgets::{library_list::desktop_style, tokens::ControlStyle};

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
impl<M: PartialEq + Send + Sync + 'static, A: Send + 'static> Widget for Panel<M, A> {
    fn render(&self) -> View {
        let scale = desktop_scale();
        (self.draw)(
            &self.data,
            computed(move || desktop_style(scale)),
            scale,
            Emit(stored(self.events.clone())),
        )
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

type Content = Arc<dyn Fn() -> View + Send + Sync>;

mod content {
    use nsh_core::prelude::*;
    #[component]
    pub(super) fn InteractivePanel() -> impl IntoElement {
        ui_kit::ui::nsh_host::provide_desktop_theme();
        view()
            .w_full()
            .flex_none()
            .child(engine_context::<super::Content>().map(|draw| draw()))
    }
}

struct Mounted<T> {
    model: Arc<T>,
    theme: DesktopTheme,
    app: Entity<AppView>,
    slots: Slots,
    scale: f32,
    transport: Arc<dyn Transport>,
}
struct Interactive<T> {
    id: ElementId,
    model: T,
    palette: Palette,
    controls: Vec<AnyElement>,
}
impl<T: Widget> IntoElement for Interactive<T> {
    type Element = gpui_kit::gpui::ViewElement<Self>;
    fn into_element(self) -> Self::Element {
        Self::Element::new(self)
    }
}
impl<T: Widget> RenderOnce for Interactive<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = f32::from(window.rem_size()) / 14.;
        let transport = desktop_image_transport(cx);
        window.with_global_id(self.id, |id, window| {
            window.with_element_state(id, |old: Option<Mounted<T>>, window| {
                let state = old
                    .filter(|m| {
                        *m.model == self.model
                            && m.scale == scale
                            && Arc::ptr_eq(&m.transport, &transport)
                            && m.theme.sync(&m.app, self.palette, scale, cx).is_ok()
                    })
                    .unwrap_or_else(|| {
                        let theme = DesktopTheme::new(self.palette, scale);
                        let model = Arc::new(self.model);
                        let slots = Slots::default();
                        let app = cx.new(|cx| {
                            let model = model.clone();
                            let draw: Content = Arc::new(move || model.render());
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
                        Mounted { model, theme, app, slots, scale, transport }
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
                            .flex_row()
                            .child(ui_kit::ui::nsh_host::slot(0).w(px(90.)).h(px(32.)))
                            .child(row.render(ctx, 32. * s, || false, move || tx.send(id)).flex_1())
                    },
                ))
            }
        }
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let (owner, cx) = app.add_window_view(|window, cx| Directory {
            folder: 1,
            hits: vec![],
            events: events(window, cx, |form: &mut Directory, event, _, _| form.hits.push(event)),
        });
        for folder in [1, 3] {
            owner.update(cx, |state, cx| {
                state.folder = folder;
                cx.notify();
            });
            for x in [32., 32., 136.] {
                cx.run_until_parked();
                cx.update(|window, cx| window.draw(cx).clear(cx));
                let center = point(px(x), px(15.));
                cx.simulate_mouse_move(center, None, Default::default());
                cx.simulate_click(center, Default::default());
            }
        }
        cx.run_until_parked();
        owner.update(cx, |form, _| assert_eq!(form.hits, [0, 0, 1, 0, 0, 3]));
    }
}
