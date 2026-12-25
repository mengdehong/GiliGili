use nsh_core::prelude::*;

pub struct MediaRail;

impl MediaRail {
    pub fn tile(
        gap: f32,
        cover: impl IntoElement,
        title: impl IntoElement,
        metadata: impl IntoElement,
    ) -> View {
        view()
            .role(AccessibilityRole::Button)
            .flex_none()
            .gap(px(gap))
            .child(cover)
            .child(title)
            .child(metadata)
    }

    pub fn heading(title: impl IntoElement, actions: impl IntoElement, gap: f32) -> View {
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(gap))
            .child(title)
            .child(actions)
    }

    pub fn strip(gap: f32, items: impl IntoIterator<Item = impl IntoElement>) -> View {
        view().flex_row().flex_none().gap(px(gap)).children(items)
    }

    pub fn scroll(
        scroller: &ElementRef,
        initial: f32,
        track: impl Fn(f32) + 'static,
        drag: impl Fn() + 'static,
    ) -> Scroll {
        scroll()
            .horizontal()
            .element_ref(scroller)
            .scrollbar(false)
            .w_full()
            .content_offset(point(px(initial.max(0.)), px(0.)))
            .on_scroll(move |e: &ScrollEvent| track(e.offset.x.0.max(0.)))
            .on_scroll_drag_start(move |_: &Point<Points>| drag())
    }
}
