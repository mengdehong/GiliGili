use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};
use async_channel::Sender;
use gpui_kit::{App, ElementId, Entity, FocusHandle, Focusable, Window, div, prelude::*};
use nsh_core::{JsonValue, element::EngineContext, prelude as ns};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_kit::ui::{
    self, Palette,
    nsh_host::{DesktopTheme, provide_desktop_theme, desktop_image_transport},
};
use ui_nsh_widgets::tokens::ControlStyle;

type Style = ns::Memo<ControlStyle>;
struct Scene(Box<dyn Fn(Style) -> ns::View + Send + Sync>);

#[ns::component]
fn Section() -> impl ns::IntoElement {
    let style = provide_desktop_theme();
    if let Some(api) = ns::engine_context::<app_core::Application>() {
        ui_nsh_widgets::rich_text::provide_previews(move |address| load_preview(&api, address));
    }
    ns::engine_context::<Scene>().map_or_else(ns::view, |scene| (scene.0)(style))
}

type Dispatch<E> = Box<dyn Fn(E, &FocusHandle, &mut Window, &mut App)>;

struct Mounted<S, E> {
    state: Arc<Mutex<Arc<S>>>,
    handle: Rc<RefCell<Dispatch<E>>>,
    theme: DesktopTheme,
    transport: Arc<dyn nsh_core::image::loader::Transport>,
    app: Entity<AppView>,
}

#[derive(IntoElement)]
struct Surface<S: PartialEq + Send + Sync + 'static, E: Send + 'static> {
    id: ElementId,
    palette: Palette,
    state: S,
    build: fn(&S, Sender<E>, Style) -> ns::View,
    handle: Dispatch<E>,
}

pub(super) fn region<S: PartialEq + Send + Sync + 'static, E: Send + 'static>(
    id: impl Into<ElementId>,
    palette: Palette,
    state: S,
    build: fn(&S, Sender<E>, Style) -> ns::View,
    handle: impl Fn(E, &FocusHandle, &mut Window, &mut App) + 'static,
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
        let scale = ui::scale(window);
        let transport = desktop_image_transport(cx);
        let app = window.with_global_id(self.id, |id, window| {
            window.with_element_state(id, |last: Option<Mounted<S, E>>, window| {
                let state = Arc::new(self.state);
                if let Some(m) = last
                    && Arc::ptr_eq(&m.transport, &transport)
                    && m.theme.sync(&m.app, self.palette, scale, cx).is_ok()
                {
                    let mut previous = m.state.lock().unwrap_or_else(|e| e.into_inner());
                    let changed = *previous != state;
                    if changed {
                        *previous = state.clone();
                    }
                    drop(previous);
                    if !changed || m.app.read(cx).send_host_event_now("comment", JsonValue::Null).is_ok()
                    {
                        *m.handle.borrow_mut() = self.handle;
                        return (m.app.clone(), m);
                    }
                }
                let (send, recv) = async_channel::bounded(64);
                let state = Arc::new(Mutex::new(state));
                let data = state.clone();
                let theme = DesktopTheme::new(self.palette, scale);
                let app = cx.new(|cx| {
                    mount(
                        &theme,
                        move |style| {
                            use ns::*;
                            let data = data.clone();
                            let read = move || data.lock().unwrap_or_else(|e| e.into_inner()).clone();
                            let model = signal(read());
                            on_host_event("comment", move |_| model.set(read()));
                            let send = send.clone();
                            view().w_full().child(dynamic(move || {
                                model.with(|item| (self.build)(item, send.clone(), style))
                            }))
                        },
                        window,
                        cx,
                    )
                });
                let handle = Rc::new(RefCell::new(self.handle));
                let dispatch = Rc::downgrade(&handle);
                let target = app.focus_handle(cx);
                window
                    .spawn(cx, async move |cx| {
                        while let Ok(event) = recv.recv().await {
                            let Some(handle) = dispatch.upgrade() else { break };
                            if cx
                                .update(|window, cx| (handle.borrow())(event, &target, window, cx))
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                (app.clone(), Mounted { state, handle, theme, transport, app })
            })
        });
        div().min_w_0().w_full().flex_none().child(app)
    }
}

pub(super) fn mount(
    theme: &DesktopTheme,
    build: impl Fn(Style) -> ns::View + Send + Sync + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::Context<AppView>,
) -> AppView {
    let mut context = EngineContext::default().with(Scene(Box::new(build)));
    if cx.has_global::<ui_core::services::Services>() {
        context = context.with(ui_core::services::application(cx));
    }
    let options = AppOptions {
        context,
        cache: CacheOptions::off(),
        transparent: true,
        ..Default::default()
    };
    let host = theme.view(options, window, cx).fit_content_height(window);
    host.on_error(|_| eprintln!("评论组件渲染失败"));
    host.load(nsh_platform_gpui::App::Rust(Root::of::<Section>()));
    host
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

#[cfg(all(test, debug_assertions))]
pub(super) fn comment_updates_keep_app_view_and_dispatch_current_state(
    app: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Render, Context};
    use ui_nsh_widgets::comments::{Action, Card};
    use std::{cell::RefCell, rc::Rc};
    struct Row(usize);
    impl Render for Row {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let owner = cx.weak_entity();
            let current = self.0;
            region(
                "comment",
                if current == 1 {
                    Palette::LIGHT
                } else {
                    Palette::DARK
                },
                current,
                |n, tx, style| {
                    use ns::*;
                    Card::new(7, "用户", text(n.to_string()).test_id("body"))
                        .action(Action::Like, n.to_string(), *n == 1)
                        .render(
                            style,
                            || false,
                            |_| false,
                            move |action| {
                                let _ = tx.try_send(action);
                            },
                        )
                },
                move |action, _, _, cx| {
                    assert_eq!(action, Action::Like);
                    owner
                        .update(cx, |row, cx| {
                            row.0 = current + 1;
                            cx.notify();
                        })
                        .unwrap();
                },
            )
        }
    }
    let ids = Rc::new(RefCell::new(Vec::new()));
    let _subscription = app.update(|cx| {
        let ids = ids.clone();
        cx.observe_new::<AppView>(move |_, _, cx| ids.borrow_mut().push(cx.weak_entity()))
    });
    let (row, cx) = app.add_window_view(|_, _| Row(0));
    cx.run_until_parked();
    let host = ids.borrow()[0].upgrade().unwrap();
    let id = host.entity_id();
    let original = cx.update(|window, cx| window.focused(cx));
    for expected in 1..=2 {
        let like = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let mut at = None;
            host.read(cx).visit_element_bounds(|name, bounds| {
                if name == "comment-like-7" {
                    at = Some(bounds.center());
                }
            });
            at.unwrap()
        });
        cx.simulate_click(like, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(row.read(cx).0, expected);
            assert_eq!(window.focused(cx), original);
            let mut body = String::new();
            host.read(cx).visit_visible_text(|name, text| {
                if name == "body" {
                    body.push_str(text);
                }
            });
            assert_eq!(body, expected.to_string());
        });
        assert_eq!(ids.borrow().len(), 1);
        assert_eq!(ids.borrow()[0].entity_id(), id);
    }
}
