use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui_kit::{TestAppContext, TestDispatcher, div, point, prelude::*, px, size};
use nsh_core::element::EngineContext;
use nsh_platform_gpui::{App, AppOptions, AppView, CacheOptions, NativeComponent, Root};

mod fixture {
    use nsh_core::prelude::*;

    #[component]
    pub(super) fn Columns() -> impl IntoElement {
        view().w_full().flex_row().gap(px(8.)).children(
            (0..2).map(|_| view().flex_1().h(px(80.)).child(native("actions").absolute().inset_0())),
        )
    }

    #[component]
    pub(super) fn Translucent() -> impl IntoElement {
        view()
            .size_full()
            .bg(rgb(0x121418).opacity(0.78))
            .border_1()
            .border_color(rgb(0xffffff).opacity(0.08))
    }

    #[component]
    pub(super) fn Rollover() -> impl IntoElement {
        view().size_full().bg(rgb(0x0000ff)).hover(|v| v.bg(rgb(0xff0000)))
    }

    #[component]
    pub(super) fn Sidebar() -> impl IntoElement {
        view()
            .w_full()
            .flex_none()
            .gap(px(7.))
            .children(["first", "last"].map(|id| {
                view()
                    .w_full()
                    .flex_none()
                    .p(px(3.5))
                    .child(view().w_full().h(px(54.)).test_id(id))
            }))
    }
}

#[derive(Clone)]
struct Actions(Rc<RefCell<Vec<gpui::Bounds<gpui::Pixels>>>>);

impl Actions {
    fn card(&self) -> gpui::Div {
        let button = || {
            let painted = self.0.clone();
            div()
                .absolute()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(17.5)))
                .on_children_prepainted(move |children, _, _| {
                    painted.borrow_mut().extend(children);
                })
        };
        div()
            .relative()
            .size_full()
            .border_1()
            .child(button().top_0().left_0())
            .child(button().bottom_0().right_0())
    }
}

impl NativeComponent for Actions {
    fn set_prop(
        &mut self,
        _: &str,
        _: Option<&nsh_core::JsonValue>,
        _: &mut gpui::Window,
        _: &mut gpui::App,
    ) {
    }

    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::App) -> Option<gpui::AnyElement> {
        Some(self.card().into_any_element())
    }
}

#[test]
fn embedded_region_preserves_both_icon_positions_across_fractional_columns() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    let actions = Actions(Default::default());
    let view = cx.update(|window, cx| {
        let actions = actions.clone();
        cx.new(|cx| {
            let options = AppOptions { cache: CacheOptions::off(), ..Default::default() };
            let view = AppView::new(options, window, cx).fit_content_height(window);
            view.register_component("actions", Rc::new(move |_| Box::new(actions.clone())));
            view.load(App::Rust(Root::of::<fixture::Columns>()));
            view
        })
    });
    let origin = point(px(10.), px(12.));
    for width in [px(994.), px(994.5), px(995.), px(994.5)] {
        let space = size(width, px(120.));
        cx.draw(origin, space, |_, _| {
            div()
                .w(width)
                .flex()
                .gap(px(8.))
                .children((0..2).map(|_| div().flex_1().h(px(80.)).child(actions.card())))
        });
        let expected = actions.0.take();
        assert_eq!(expected.len(), 4);
        cx.draw(origin, space, |_, _| div().w(width).child(view.clone()));
        let mut actual = actions.0.take();
        actual.sort_by_key(|b| b.left());
        assert_eq!(actual, expected, "width = {width:?}");
    }
}

#[test]
fn embedded_region_measures_the_first_frame_and_each_resize_in_the_host_pixel_grid() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let cx = app.add_empty_window();
    let (view, inset) = cx.update(|window, cx| {
        let view = cx.new(|cx| {
            let options = AppOptions { cache: CacheOptions::off(), ..Default::default() };
            let view = AppView::new(options, window, cx).fit_content_height(window);
            view.load(App::Rust(Root::of::<fixture::Sidebar>()));
            view
        });
        (view, window.pixel_snap(px(3.5)))
    });
    let row_height = px(54.) + inset * 2.;
    let height = row_height * 2. + px(7.);
    for width in [px(267.), px(334.), px(267.)] {
        let next = Rc::new(Cell::new(None));
        let top = next.clone();
        let origin = point(px(8.), px(10.));
        cx.draw(origin, size(width, px(500.)), |_, _| {
            div()
                .w(width)
                .flex()
                .flex_col()
                .child(view.clone())
                .child(div().h(px(10.)))
                .on_children_prepainted(move |bounds, _, _| top.set(bounds.get(1).map(|b| b.top())))
        });
        assert_eq!(next.get(), Some(origin.y + height));
        let mut rows = Vec::new();
        view.read_with(cx, |view, _| {
            view.visit_element_bounds(|_, bounds| rows.push(bounds));
        });
        rows.sort_by_key(|row| row.top());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].origin, origin + point(inset, inset));
        assert_eq!(rows[0].size, size(width - inset * 2., px(54.)));
        assert_eq!(rows[1].top(), rows[0].top() + row_height + px(7.));
        assert_eq!(EngineContext::snap_length(3.5), 3.5);
    }
}

#[test]
fn embedded_region_accounts_for_a_stationary_pointer_on_mount_and_occlusion() {
    struct Page {
        panel: Option<gpui::Entity<AppView>>,
        covered: bool,
        left: f32,
    }

    impl gpui::Render for Page {
        fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .relative()
                .w(px(320.))
                .h(px(180.))
                .child(
                    div()
                        .absolute()
                        .left(px(self.left))
                        .size(px(120.))
                        .children(self.panel.clone()),
                )
                .when(self.covered, |frame| frame.child(div().absolute().inset_0().occlude()))
        }
    }
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (page, cx) = app.add_window_view(|_, _| Page { panel: None, covered: false, left: 0. });
    cx.simulate_mouse_move(point(px(54.), px(54.)), None, Default::default());
    let host = cx.update(|window, cx| {
        cx.new(|cx| {
            let host = AppView::new(
                AppOptions {
                    cache: CacheOptions::off(),
                    transparent: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .hosted(window);
            host.load(App::Rust(Root::of::<fixture::Rollover>()));
            host
        })
    });
    for (covered, left, hovered) in [
        (false, 0., true),
        (true, 0., false),
        (false, 0., true),
        (false, 150., false),
        (false, 25., true),
    ] {
        page.update(cx, |page, cx| {
            page.panel = Some(host.clone());
            page.covered = covered;
            page.left = left;
            cx.notify();
        });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let expected = gpui::Background::from(gpui::rgb(if hovered { 0xff0000 } else { 0x0000ff }));
            assert!(
                window.rendered_scene().quads.iter().any(|q| q.background == expected),
                "covered={covered} left={left} hover={hovered}"
            );
        });
    }
}

#[test]
fn embedded_region_keeps_the_original_host_palette_alpha() {
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (_, cx) = app.add_window_view(|window, cx| {
        let options = AppOptions {
            cache: CacheOptions::off(),
            transparent: true,
            ..Default::default()
        };
        let panel = AppView::new(options, window, cx).hosted(window).with_host_colors([
            nsh_core::color::rgb(0x121418).opacity(0.78),
            nsh_core::color::rgb(0xffffff).opacity(0.08),
        ]);
        panel.load(App::Rust(Root::of::<fixture::Translucent>()));
        panel
    });
    cx.run_until_parked();
    cx.update(|window, _| {
        let quads = &window.rendered_scene().quads;
        let fill = gpui::Background::from(gpui::rgb(0x121418).opacity(0.78));
        assert!(quads.iter().any(|q| q.background == fill));
        assert!(quads.iter().any(|q| q.border_color.a == 0.08));
    });
}
