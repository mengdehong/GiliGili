use super::*;

#[derive(Clone, Copy)]
pub struct MediaRail {
    ctx: Memo<UiContext>,
    scroller: ElementRef,
    width: Signal<f32>,
}

impl MediaRail {
    pub fn new(ctx: Memo<UiContext>) -> Self {
        Self {
            ctx,
            scroller: element_ref(),
            width: signal(0_f32),
        }
    }
    fn large(self) -> bool {
        self.ctx.get_untracked().family() == UiFamily::LargeScreen
    }
    fn gap(self) -> f32 {
        if self.large() { design::GUTTER } else { 6. }
    }
    pub fn item_width(self) -> f32 {
        let ctx = self.ctx.get();
        if !self.large() {
            return ((ctx.content_width() - 34.) / 2.2).clamp(96., 215.);
        }
        let width = self.width.get().max(1.);
        let target = if ctx.is_tv() { 238. } else { 204. };
        let visible = (width / target).floor().clamp(1., 7.);
        (width / (visible + 0.2)).clamp(138., 260.) - self.gap()
    }
    pub fn has_controls(self, count: usize) -> bool {
        let width = self.width.get();
        !self.ctx.get().is_tv() && width > 440. && self.extent(count) > width
    }
    fn extent(self, count: usize) -> f32 {
        (count as f32 * (self.item_width() + self.gap()) - self.gap()).max(0.)
    }
    pub fn page(self, count: usize, current: f32, forward: bool) {
        let width = self.width.get();
        let stride = self.item_width() + self.gap();
        let page = (width / stride).floor().max(1.) * stride;
        let max = (self.extent(count) - width).max(0.);
        self.scroller.scroll_to_offset(
            px((current + if forward { page } else { -page }).clamp(0., max)),
            true,
        );
    }
    pub fn row(
        self,
        id: &str,
        initial: f32,
        track: impl Fn(f32) + 'static,
        drag: impl Fn() + 'static,
        items: impl IntoIterator<Item = View>,
    ) -> Scroll {
        let large = self.large();
        scroll()
            .horizontal()
            .element_ref(&self.scroller)
            .scrollbar(false)
            .w_full()
            .on_layout(move |bounds: &Bounds<Points>| self.width.set(bounds.size.width.0))
            .h(move || {
                let scale = TypeScale::for_distance(self.ctx.get().distance);
                px(self.item_width() * 9. / 16.
                    + if large {
                        scale.card_title + scale.meta + 30.
                    } else {
                        55.
                    })
            })
            .test_id(id)
            .content_offset(point(px(initial.max(0.)), px(0.)))
            .on_scroll(move |e: &ScrollEvent| track(e.offset.x.0.max(0.)))
            .on_scroll_drag_start(move |_: &Point<Points>| drag())
            .child(
                view()
                    .flex_row()
                    .gap(px(self.gap()))
                    .px(px(if large { 0. } else { 12. }))
                    .children(items),
            )
    }
    pub fn item(
        self,
        id: &str,
        video: Video,
        more: Option<impl Fn() + Copy + 'static>,
        focused: impl Fn() -> bool + Copy + 'static,
        press: impl Fn() + 'static,
    ) -> View {
        let ctx = self.ctx;
        let large = self.large();
        let scale = TypeScale::for_distance(ctx.get_untracked().distance);
        let secondary = [Some(video.owner.clone()), video.watched(true)]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let title = video.title.clone();
        let summary = video.summary();
        let views = video.views;
        let video = Rc::new(video);
        let cover = VideoCover {
            ctx,
            data: computed(move || video.clone()),
        };
        let style = ui_nsh_widgets::RailStyle {
            title_size: if large { scale.card_title } else { 13. },
            title_lines: 1,
            title_weight: large.then_some(design::CARD_WEIGHT),
            subtitle_size: if large { scale.meta } else { 11. },
            gap: if large { design::TITLE_GAP } else { 4. },
        };
        let base = style
            .tile(
                cover
                    .render(
                        Format::Rail,
                        move || if large { scale.badge } else { 11. },
                        || false,
                    )
                    .w_full(),
                title,
                secondary,
                [tokens::INK, tokens::MUTED],
                more.map(|open| {
                    view()
                        .w(px(26.))
                        .h(px(22.))
                        .items_center()
                        .justify_center()
                        .test_id(&format!("{id}-more"))
                        .role(AccessibilityRole::Button)
                        .label("更多操作")
                        .child(icon(MORE_HORIZ, 15., || tokens::MUTED.rgba()))
                        .on_press(open)
                })
                .or_else(|| {
                    views.filter(|_| large).map(|count| {
                        view()
                            .flex_row()
                            .gap(px(3.))
                            .items_center()
                            .child(icon(EYE, scale.meta, || tokens::MUTED.rgba()))
                            .child(label(number(count), scale.meta, tokens::MUTED))
                    })
                }),
            )
            .test_id(id)
            .element_ref(&reveal_focused(ctx, focused))
            .label(summary)
            .accessibility_state(move || selection(shows_focus(ctx.get(), focused())))
            .on_press(press)
            .w(move || px(self.item_width()));
        let base = if let Some(open) = more {
            base.on_long_press(open)
        } else {
            base
        };
        focus_chrome(base, ctx, focused, || false, tokens::radius::MD)
    }
}
