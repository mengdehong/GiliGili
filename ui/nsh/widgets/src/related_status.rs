use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub struct RelatedStatus {
    pub scale: f32,
    pub ink: Rgba,
    pub muted: Rgba,
    pub meta: Rgba,
    pub wallpaper: bool,
}

impl RelatedStatus {
    pub const PLACEHOLDER_WIDTHS: [f32; 4] = [0.88, 0.72, 0.8, 0.65];
    pub const EMPTY: &'static str = "暂无相关推荐";
    pub const FAILED: &'static str = "相关推荐加载失败";
    pub const RETRY: &'static str = "重试";

    pub fn loading(self, index: usize, season: bool, fill: Rgba, outline: Rgba) -> View {
        let scale = self.scale;
        let (width, height) = if season { (48., 64.) } else { (96., 54.) };
        let cover = view()
            .flex_none()
            .w(px(width * scale))
            .h(px(height * scale))
            .rounded(px(5.25 * scale))
            .bg(fill)
            .when(!season, |cover| {
                cover
                    .child(view().size_full().rounded(px(4.)).bg(fill))
                    .child(
                        view()
                            .absolute()
                            .inset_0()
                            .rounded(px(4.))
                            .border(px(1.))
                            .border_color(outline),
                    )
            });
        let gap = px(10.5 * scale);
        let first = Self::PLACEHOLDER_WIDTHS[index % Self::PLACEHOLDER_WIDTHS.len()];
        view()
            .test_id(&format!("related-skeleton-{index}"))
            .w_full()
            .flex_none()
            .flex_row()
            .items_center()
            .p(px(3.5 * scale))
            .gap(gap)
            .child(cover)
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(gap)
                    .children([first, 0.4].map(|fraction| {
                        view()
                            .w(percentage(fraction))
                            .h(gap)
                            .rounded(px(3.5 * scale))
                            .bg(fill)
                    })),
            )
    }

    pub fn empty(self) -> View {
        view().w_full().flex_none().child(
            text(Self::EMPTY)
                .test_id("related-status-title")
                .text_size(px(12.25 * self.scale))
                .tabular_nums()
                .when(self.wallpaper, |label| {
                    label.font_weight(FontWeight::MEDIUM)
                })
                .text_color(self.meta),
        )
    }

    pub fn panel(
        self,
        icon: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        message: Option<String>,
        retry: Option<impl IntoElement>,
    ) -> View {
        panel_body(
            view().size(px(24.)).flex_none().child(icon),
            text(title)
                .test_id("related-status-title")
                .text_center()
                .text_size(px(16. * self.scale))
                .line_height(px(24. * self.scale)),
            message.map(|message| {
                text(message)
                    .test_id("related-status-message")
                    .text_center()
                    .text_size(px(14. * self.scale))
                    .line_height(px(22. * self.scale))
            }),
            [self.ink, self.muted],
            self.scale,
        )
        .w_full()
        .flex_none()
        .min_h(px(192.))
        .p(px(24.))
        .child(retry.map(|action| view().test_id("related-retry").flex_none().child(action)))
    }
}

fn panel_body<T: IntoReactive<AdaptiveColor>>(
    icon: impl IntoElement,
    title: Text,
    message: Option<Text>,
    [ink, muted]: [T; 2],
    scale: f32,
) -> View {
    view()
        .min_w_0()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .child(icon)
        .child(title.font_weight(FontWeight::MEDIUM).text_color(ink))
        .child(message.map(|label| label.max_w(px(400. * scale)).text_color(muted)))
}

pub fn notice_panel<I: IntoElement, T: IntoReactive<AdaptiveColor>>(
    icon: impl Fn() -> I + 'static,
    title: impl IntoReactive<SharedString>,
    detail: Option<String>,
    colors: [T; 2],
    sizes: impl Fn() -> [f32; 2] + Copy + 'static,
) -> View {
    let roomy = signal(false);
    panel_body(
        when(move || roomy.get(), icon),
        text(title)
            .text_size(move || px(sizes()[0]))
            .number_of_lines(3),
        detail.map(|message| text(message).text_size(move || px(sizes()[1]))),
        colors,
        1.,
    )
    .flex_1()
    .on_layout(move |bounds: &Bounds<Points>| roomy.set(bounds.size.height.0 >= 128.))
    .px(px(16.))
}
