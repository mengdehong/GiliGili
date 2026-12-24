use nsh_core::prelude::*;

pub fn video_tile() -> View {
    view().w_full().flex_col().role(AccessibilityRole::Button)
}

pub struct TitleMetrics {
    pub size: f32,
    pub line_height: f32,
    pub single_line: bool,
}

pub fn tile_caption(
    title: impl IntoReactive<SharedString>,
    metrics: impl Fn() -> TitleMetrics + Copy + 'static,
    weight: FontWeight,
    color: impl IntoReactive<AdaptiveColor>,
    metadata: impl IntoElement,
) -> View {
    view()
        .w_full()
        .child(
            text(title)
                .number_of_lines(2)
                .h(move || {
                    let metrics = metrics();
                    px(metrics.line_height * if metrics.single_line { 1. } else { 2. })
                })
                .line_height(move || px(metrics().line_height))
                .font_weight(weight)
                .text_size(move || px(metrics().size))
                .text_color(color),
        )
        .child(metadata)
}

#[derive(Clone, Copy)]
pub struct FinishedStyle {
    pub max_width: f32,
    pub title_line: f32,
    pub metadata_line: f32,
}

impl FinishedStyle {
    pub fn tile(
        self,
        cover: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        metadata: impl IntoReactive<SharedString>,
    ) -> View {
        video_tile().child(cover).child(
            tile_caption(
                title,
                move || TitleMetrics {
                    size: 12.25,
                    line_height: self.title_line,
                    single_line: false,
                },
                FontWeight::NORMAL,
                rgb(0xffffff),
                text(metadata)
                    .number_of_lines(1)
                    .text_size(px(10.5))
                    .text_color(rgb(0xffffff).opacity(0.66))
                    .h(px(self.metadata_line))
                    .line_height(px(self.metadata_line))
                    .mr(px(20.)),
            )
            .px(px(7.))
            .py(px(3.5)),
        )
    }
}
