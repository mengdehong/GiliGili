use std::sync::Arc;

use gpui::{
    App, AppContext, Entity, IntoElement, RenderOnce, Window, InteractiveElement as _, ParentElement,
    Styled,
};
use ui_nsh_widgets::dynamics::MenuHost;
use nsh_core::{element::EngineContext, prelude as ns};
use nsh_platform_gpui::{AppOptions, AppView, CacheOptions, Root};
use ui_kit::ui::nsh_host::{self, DesktopTheme, Surface, Widget};

struct Content(Box<dyn Fn() -> ns::View + Send + Sync>);

#[ns::component]
fn Interactive() -> impl ns::IntoElement {
    ns::provide_context(nsh_host::provide_desktop_theme());
    ns::engine_context::<Content>().map_or_else(ns::view, |content| (content.0)())
}

pub(crate) fn control_style() -> ns::Memo<ui_nsh_widgets::tokens::ControlStyle> {
    ns::use_context().unwrap_or_else(nsh_host::provide_desktop_theme)
}

struct Mounted<T> {
    model: Arc<T>,
    theme: DesktopTheme,
    menu: MenuHost,
    app: Entity<AppView>,
    transport: Arc<dyn nsh_core::image::loader::Transport>,
    density: f32,
    scale: f32,
    font: gpui::Font,
}

#[derive(IntoElement)]
pub struct Controls<T: Widget>(pub Surface<T>);

impl<T: Widget> RenderOnce for Controls<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Surface { id, model, palette, slots } = self.0;
        debug_assert!(slots.is_empty());
        let scale = f32::from(window.rem_size()) / 14.;
        let density = window.scale_factor();
        let font = window.text_style().font();
        let transport = nsh_host::desktop_image_transport(cx);
        window.with_global_id(id, |id, w| {
            w.with_element_state(id, |last: Option<Mounted<T>>, w| {
                let mounted = last
                    .filter(|m| {
                        *m.model == model
                            && m.scale == scale
                            && m.density == density
                            && m.font == font
                            && Arc::ptr_eq(&m.transport, &transport)
                            && m.theme.sync(&m.app, palette, scale, cx).is_ok()
                    })
                    .unwrap_or_else(|| {
                        let theme = DesktopTheme::new(palette, scale);
                        let model = Arc::new(model);
                        let draw = model.clone();
                        let menu = MenuHost::default();
                        let app = cx.new(|cx| {
                            let options = AppOptions {
                                context: EngineContext::default()
                                    .with(menu.clone())
                                    .with(Content(Box::new(move || draw.render()))),
                                cache: CacheOptions::off(),
                                transparent: true,
                                ..Default::default()
                            };
                            let app =
                                theme.view(options, w, cx).fit_content_height(w).overflow_visible();
                            app.load(nsh_platform_gpui::App::Rust(Root::of::<Interactive>()));
                            app
                        });
                        Mounted {
                            model,
                            theme,
                            menu,
                            app,
                            transport,
                            scale,
                            density,
                            font,
                        }
                    });
                let menu = mounted.menu.clone();
                let app = mounted.app.clone();
                let surface = gpui::div()
                    .w_full()
                    .on_action(move |_: &ui_core::actions::Dismiss, _, cx| {
                        if !menu.is_open()
                            || app
                                .read(cx)
                                .send_host_event_now(MenuHost::DISMISS, nsh_core::JsonValue::Null)
                                .is_err()
                        {
                            cx.propagate();
                        }
                    })
                    .child(mounted.app.clone());
                (surface, mounted)
            })
        })
    }
}
