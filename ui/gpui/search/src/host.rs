use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use super::{SearchView, Results, ResultsState, SearchAccount};
use ui_kit::ui::{self, browse::BrowseSections};
use ui_nsh_widgets::search::{Feedback, Recovery};
use gpui_kit::{
    Context, Div, Entity,
    assets::IconName,
    component::{
        Sizable, Size,
        button::{Button, ButtonVariants},
        input::Input,
    },
    px,
};
use std::{
    sync::{Arc, Mutex},
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};
use async_channel::Sender;
use gpui_kit::{App, Window, IntoElement, RenderOnce, ElementId, AnyElement, Task, div, prelude::*};
use nsh_core::prelude as ns;
use ui_kit::ui::{
    Palette,
    nsh_host::{self, Widget, Surface},
};
use ui_nsh_widgets::{browse, tokens::ControlStyle};

pub fn style() -> ns::Memo<ControlStyle> {
    ns::use_context::<ns::Memo<ControlStyle>>().unwrap_or_else(|| {
        ns::computed(|| nsh_host::control_style_from_desktop(&Palette::DARK, nsh_host::desktop_scale()))
    })
}

type Handler<E> = Box<dyn Fn(E, &mut Window, &mut App)>;

struct Listener<M, E> {
    model: Arc<Mutex<Arc<M>>>,
    font: gpui_kit::gpui::Font,
    app: gpui_kit::Entity<AppView>,
    theme: nsh_host::DesktopTheme,
    density: f32,
    scale: f32,
    transport: Arc<dyn nsh_core::image::loader::Transport>,
    handler: Rc<RefCell<Handler<E>>>,
    _task: Task<()>,
}

type Build<M, E> = Box<dyn Fn(ns::Signal<Arc<M>>, Sender<E>) -> ns::View + Send + Sync>;
struct Controls(Box<dyn Fn() -> ns::View + Send + Sync>);

#[ns::component]
fn Panel() -> impl ns::IntoElement {
    let style = nsh_host::provide_desktop_theme();
    ns::provide_context(style);
    ns::engine_context::<Controls>().map_or_else(ns::view, |controls| (controls.0)())
}

#[derive(IntoElement)]
struct Actions<M: PartialEq + Send + Sync + 'static, E: Send + 'static> {
    id: ElementId,
    palette: Palette,
    state: M,
    build: Build<M, E>,
    handle: Handler<E>,
}
impl<M: PartialEq + Send + Sync + 'static, E: Send + 'static> RenderOnce for Actions<M, E> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scale = ui_kit::ui::scale(window);
        let density = window.scale_factor();
        let transport = nsh_host::desktop_image_transport(cx);
        let font = window.text_style().font();
        let next = Arc::new(self.state);
        window.with_global_id(self.id, |id, window| {
            window.with_element_state(id, |last: Option<Listener<M, E>>, window| {
                let listener = if let Some(last) = last
                    .filter(|m| {
                        m.font == font
                            && m.scale == scale
                            && m.density == density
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
                        m.app
                            .read(cx)
                            .send_host_event_now("actions", nsh_core::JsonValue::Null)
                            .is_ok()
                    }) {
                    *last.handler.borrow_mut() = self.handle;
                    last
                } else {
                    let (send, recv) = async_channel::bounded(32);
                    let theme = nsh_host::DesktopTheme::new(self.palette, scale);
                    let model = Arc::new(Mutex::new(next));
                    let data = model.clone();
                    let controls = Controls(Box::new(move || {
                        let data = data.clone();
                        let read = move || data.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        let state = ns::signal(read());
                        ns::on_host_event("actions", move |_| state.set(read()));
                        (self.build)(state, send.clone())
                    }));
                    let app = cx.new(|cx| {
                        let options = AppOptions {
                            context: nsh_core::element::EngineContext::default().with(controls),
                            cache: CacheOptions::off(),
                            transparent: true,
                            ..Default::default()
                        };
                        let app = theme.view(options, window, cx).fit_content_height(window);
                        app.on_error(|_| eprintln!("浏览控件渲染失败"));
                        app.load(nsh_platform_gpui::App::Rust(Root::of::<Panel>()));
                        app
                    });
                    let handler = Rc::new(RefCell::new(self.handle));
                    let callback = handler.clone();
                    let task = window.spawn(cx, async move |cx| {
                        while let Ok(event) = recv.recv().await {
                            if cx.update(|window, cx| (callback.borrow())(event, window, cx)).is_err() {
                                break;
                            }
                        }
                    });
                    Listener {
                        model,
                        font,
                        app,
                        theme,
                        scale,
                        density,
                        transport,
                        handler,
                        _task: task,
                    }
                };
                (listener.app.clone(), listener)
            })
        })
    }
}

pub fn actions<M: PartialEq + Send + Sync + 'static, E: Send + 'static>(
    id: impl Into<ElementId>,
    palette: Palette,
    state: M,
    build: fn(&M, Sender<E>) -> ns::View,
    handle: impl Fn(E, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Actions {
        id: id.into(),
        palette,
        state,
        build: Box::new(move |state, send| {
            use nsh_core::prelude::*;
            view()
                .w_full()
                .child(dynamic(move || build(&state.get(), send.clone())))
        }),
        handle: Box::new(handle),
    }
    .into_any_element()
}

#[derive(PartialEq)]
struct Tabs {
    id: &'static str,
    labels: Vec<String>,
    selected: Option<usize>,
}

pub fn tabs(
    id: &'static str,
    palette: Palette,
    labels: impl IntoIterator<Item = impl Into<String>>,
    selected: Option<usize>,
    select: impl Fn(usize, bool, &mut Window, &mut App) + 'static,
) -> gpui_kit::Div {
    tab_strip(id, palette, labels, selected, false, select)
}

pub fn underlined_tabs(
    id: &'static str,
    palette: Palette,
    labels: impl IntoIterator<Item = impl Into<String>>,
    selected: Option<usize>,
    select: impl Fn(usize, bool, &mut Window, &mut App) + 'static,
) -> gpui_kit::Div {
    tab_strip(id, palette, labels, selected, true, select)
}

fn tab_strip(
    id: &'static str,
    palette: Palette,
    labels: impl IntoIterator<Item = impl Into<String>>,
    selected: Option<usize>,
    underline: bool,
    select: impl Fn(usize, bool, &mut Window, &mut App) + 'static,
) -> gpui_kit::Div {
    let state = Tabs {
        id,
        labels: labels.into_iter().map(Into::into).collect(),
        selected,
    };
    div().w_full().min_w_0().h(ui::browse::CONTROL_HEIGHT).child(Actions {
        id: id.into(),
        palette,
        state,
        build: Box::new(move |state: ns::Signal<Arc<Tabs>>, send: Sender<(usize, bool)>| {
            use nsh_core::prelude::*;
            let ctx = style();
            let previous = stored(None::<(usize, Instant)>);
            let row = dynamic(move || {
                let tabs = state.get();
                view().flex_row().gap(px(2.)).items_center().children(
                    tabs.labels.iter().enumerate().map(|(index, label)| {
                        let send = send.clone();
                        browse::tab_with_indicator(
                            ctx,
                            &format!("{}-{index}", tabs.id),
                            label.clone(),
                            Some(index) == tabs.selected,
                            underline,
                            || false,
                            move || {
                                let now = Instant::now();
                                let twice = previous.get().is_some_and(|(i, t)| {
                                    i == index && now.duration_since(t) < Duration::from_millis(450)
                                });
                                previous.replace((!twice).then_some((index, now)));
                                let _ = send.try_send((index, twice));
                            },
                        )
                    }),
                )
            });
            view().w_full().h(move || px(ctx.get().scale.tab_height)).child(
                scroll()
                    .horizontal()
                    .scrollbar(false)
                    .w_full()
                    .child(view().flex_row().child(row)),
            )
        }),
        handle: Box::new(move |(index, twice), window, cx| select(index, twice, window, cx)),
    })
}

#[derive(PartialEq)]
pub struct Live(pub browse::LiveCard);
impl Widget for Live {
    fn render(&self) -> ns::View {
        use nsh_core::prelude::*;
        self.0.view(nsh_host::slot(0).size_full())
    }
}

#[derive(PartialEq)]
struct Trigger(browse::Filter);
impl Widget for Trigger {
    fn render(&self) -> ns::View {
        use nsh_core::prelude::*;
        self.0
            .view(style(), || false, || {})
            .w_full()
            .pointer_events(PointerEvents::None)
    }
}
pub fn filter(
    id: impl Into<ElementId>,
    model: browse::Filter,
    palette: Palette,
) -> gpui_kit::component::button::Button {
    use gpui_kit::component::{
        Sizable,
        button::{Button, ButtonVariants},
    };
    let width = model
        .label
        .chars()
        .map(|c| {
            if c.is_ascii() {
                8.
            } else {
                ui_core::design::TAB_FONT
            }
        })
        .sum::<f32>()
        + 36.;
    let label = if model.sort {
        format!("排序 · {}", model.label)
    } else {
        model.label.clone()
    };
    Button::new(id)
        .small()
        .ghost()
        .p_0()
        .h(ui_kit::ui::browse::CONTROL_HEIGHT)
        .accessibility_label(label)
        .when(model.sort, |button| button.icon(IconName::ArrowUpDown))
        .child(div().w(ui_kit::ui::rem(width)).child(Surface {
            id: "trigger".into(),
            palette,
            model: Trigger(model),
            slots: vec![],
        }))
}

#[derive(PartialEq)]
struct Notice {
    kind: ui_nsh_widgets::status::Notice,
    title: String,
    detail: Option<String>,
}
impl Widget for Notice {
    fn render(&self) -> ns::View {
        use nsh_core::prelude::*;
        self.kind
            .panel(style(), self.title.clone(), self.detail.clone())
            .flex_none()
            .w_full()
            .py(px(18.))
    }
}
pub fn notice(
    palette: Palette,
    kind: ui_nsh_widgets::status::Notice,
    title: impl Into<String>,
    detail: Option<String>,
) -> gpui_kit::Div {
    let title = title.into();
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .child(div().w_full().child(Surface {
            id: format!("browse-notice-{title}").into(),
            model: Notice { kind, title, detail },
            palette,
            slots: vec![],
        }))
}

const EMPTY_RESULTS_HEIGHT: f32 = 192.;

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = ui::scale(window);
        let inset = self.layout.inset;
        let width = self.layout.width;
        let center_content = |content: Div| content.w(width).max_w_full().mx_auto();
        let feedback = self.notice.as_ref().map(|notice| {
            div()
                .flex_none()
                .bg(self.palette.surface_fill())
                .border_b_1()
                .border_color(self.palette.panel_border())
                .px(inset)
                .py_2()
                .child(center_content(ui::caption(self.palette).text_sm().child(notice.clone())))
        });
        let sections = BrowseSections::new().leading(self.suggestion_panel(cx));
        let (header, body) = match &self.results {
            Some(results) => {
                (Some(self.results_header(window, cx)), self.results_body(results, window, cx))
            }
            None => (None, self.home_panel(f32::from(width) / scale, cx)),
        };
        let has_results = self.results.is_some();
        let show_actions = has_results && ui::browse::scroll_actions_visible(&self.scroll);
        let scroll = self.scroll.clone();
        let view = cx.weak_entity();
        let waiting = self
            .results
            .as_ref()
            .is_some_and(|results| matches!(results.state, ResultsState::Waiting(_)));
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .children(feedback)
            .children(header.map(|header| div().flex_none().px(inset).child(center_content(header))))
            .child(
                ui::scroll_area(
                    &self.scroll,
                    div()
                        .id("search-content")
                        .track_focus(&self.results_focus)
                        .px(inset)
                        .pb_2()
                        .child(center_content(sections.render()).child(body)),
                )
                .on_children_prepainted(move |_, window, cx| {
                    let changed =
                        has_results && ui::browse::scroll_actions_visible(&scroll) != show_actions;
                    let prefetch = waiting && ui::browse::near_scroll_end(&scroll);
                    if changed || prefetch {
                        let view = view.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |view, cx| {
                                if prefetch {
                                    view.prefetch_next_page(cx);
                                }
                                if changed {
                                    cx.notify();
                                }
                            });
                        });
                    }
                }),
            )
            .when(show_actions, |root| {
                root.child(ui::browse::scroll_actions(
                    self.palette,
                    width,
                    None,
                    ui::browse::scroll_top_button("search-scroll-top")
                        .on_click(cx.listener(|view, _, _, cx| view.scroll_to_top(cx))),
                    cx,
                ))
            })
    }
}

impl SearchView {
    pub fn toolbar_input(&self, view: &Entity<Self>, scale: f32, window: &Window) -> Input {
        ui::page::titlebar_search_input(&self.input, scale, self.palette).prefix(
            Button::new("submit-search")
                .ghost()
                .with_size(Size::Size(px(20. * scale)))
                .icon(IconName::Search)
                .accessibility_label("搜索")
                .tooltip("搜索")
                .on_click(window.listener_for(view, |view, _, window, cx| view.submit(window, cx))),
        )
    }

    fn results_body(&self, results: &Results, window: &Window, cx: &Context<Self>) -> Div {
        let interactive = results.key.account == SearchAccount::current(cx);
        let empty = results.ready.visible_items(self.visibility()).next().is_none();
        let feedback = match &results.state {
            ResultsState::InvalidFilters(message) => Some(Feedback::Invalid(message.to_string())),
            ResultsState::Failed { error, .. } => Some(Feedback::Failed {
                message: error.to_string(),
                retry: error.can_retry(),
                first_page: results.ready.items.is_empty(),
            }),
            ResultsState::End => Some(if empty { Feedback::Empty } else { Feedback::End }),
            ResultsState::Paused(_) => Some(Feedback::Paused),
            ResultsState::Waiting(_) | ResultsState::Loading { .. } => None,
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!empty, |body| body.child(self.results_grid(results, interactive, window, cx)));
        if let Some(state) = feedback {
            let owner = cx.weak_entity();
            let key = results.key.clone();
            body = body.child(actions(
                "search-feedback",
                self.palette,
                state,
                |state, send| {
                    let send = ns::stored(send);
                    state.view(style(), move |event| {
                        send.with(|s| {
                            let _ = s.try_send(event);
                        })
                    })
                },
                move |event, _, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if view.results.as_ref().is_none_or(|r| r.key != key) {
                            return;
                        }
                        match event {
                            Recovery::Retry => view.retry_page(cx),
                            Recovery::Resume => view.resume_page(cx),
                            Recovery::Web => {
                                let query = url::form_urlencoded::Serializer::new(String::new())
                                    .append_pair("keyword", &key.keyword)
                                    .finish();
                                cx.open_url(&format!("https://search.bilibili.com/all?{query}"));
                            }
                        }
                    });
                },
            ));
        } else if let ResultsState::Loading { delay, .. } = &results.state {
            body = body.child(
                ui::browse::pagination_footer(self.palette)
                    .when(empty, |v| v.min_h(ui::rem(EMPTY_RESULTS_HEIGHT)))
                    .when(delay.is_none(), |v| {
                        v.child(if self.embedded_player_visible {
                            ui::append_loading(cx)
                        } else {
                            ui::append_loading_retained(cx)
                        })
                    }),
            );
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Render, TestAppContext, TestDispatcher};
    struct Page(Option<usize>);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let owner = cx.weak_entity();
            div().w(px(300.)).child(tabs(
                "categories",
                Palette::DARK,
                ["All", "Video"],
                self.0,
                move |index, _, _, cx| {
                    let _ = owner.update(cx, |page, cx| {
                        page.0 = Some(index);
                        cx.notify();
                    });
                },
            ))
        }
    }
    #[test]
    fn desktop_tabs_route_clicks_after_rerender() {
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mounts = Rc::new(RefCell::new(Vec::new()));
        let seen = mounts.clone();
        let _observe = app.update(|cx| {
            cx.observe_new::<AppView>(move |_, _, cx| seen.borrow_mut().push(cx.weak_entity()))
        });
        let (entity, cx) = app.add_window_view(|_, _| Page(None));
        for index in 0..2 {
            let deadline = Instant::now() + Duration::from_secs(5);
            let center = loop {
                cx.run_until_parked();
                let center = cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    let mut center = None;
                    if let Some(app) = mounts.borrow().last().and_then(|app| app.upgrade()) {
                        app.read(cx).visit_element_bounds(|id, bounds| {
                            if id == format!("categories-{index}") && !bounds.is_empty() {
                                center = Some(bounds.center());
                            }
                        });
                    }
                    center
                });
                if let Some(center) = center {
                    break center;
                }
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            };
            cx.simulate_click(center, Default::default());
            while entity.update(cx, |page, _| page.0) != Some(index) {
                cx.run_until_parked();
                cx.update(|window, cx| window.draw(cx).clear(cx));
                assert!(Instant::now() < deadline, "tab {index} at {center:?}");
                std::thread::yield_now();
            }
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(mounts.borrow().len(), 1);
        }
    }
}
