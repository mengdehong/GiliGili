use nsh_core::prelude::*;

pub fn video_tile() -> View {
    view().w_full().flex_col().role(AccessibilityRole::Button)
}

pub struct TitleMetrics {
    pub size: f32,
    pub line_height: f32,
    pub single_line: bool,
}

pub fn tile_title(
    title: Text,
    metrics: impl Fn() -> TitleMetrics + Copy + 'static,
    weight: FontWeight,
    color: impl IntoReactive<AdaptiveColor>,
) -> Text {
    title
        .number_of_lines(2)
        .h(move || {
            let metrics = metrics();
            px(metrics.line_height * if metrics.single_line { 1. } else { 2. })
        })
        .line_height(move || px(metrics().line_height))
        .font_weight(weight)
        .text_size(move || px(metrics().size))
        .text_color(color)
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
        .child(tile_title(text(title), metrics, weight, color))
        .child(metadata)
}

pub fn tile_owner(
    owner: impl IntoReactive<SharedString>,
    scale: impl Fn() -> f32 + 'static,
    portrait: bool,
    color: impl IntoReactive<AdaptiveColor>,
) -> Text {
    text(owner)
        .number_of_lines(1)
        .font_weight(if portrait {
            FontWeight::NORMAL
        } else {
            FontWeight::MEDIUM
        })
        .text_color(color)
        .text_size(move || px(12. * scale()))
}

pub fn tile_metadata(
    gap: impl IntoReactive<Length>,
    height: impl IntoReactive<Length>,
    menu: impl IntoReactive<Length>,
) -> View {
    view().flex_row().items_center().gap(gap).h(height).pr(menu)
}

#[derive(Clone, Copy)]
pub struct RailStyle {
    pub title_size: f32,
    pub title_lines: u32,
    pub title_weight: Option<u16>,
    pub subtitle_size: f32,
    pub gap: f32,
}

impl RailStyle {
    pub fn title(
        self,
        title: impl IntoReactive<SharedString>,
        ink: impl IntoReactive<AdaptiveColor>,
    ) -> Text {
        let title = text(title)
            .text_size(px(self.title_size))
            .text_color(ink)
            .number_of_lines(self.title_lines);
        match self.title_weight {
            Some(weight) => title.font_weight(FontWeight(weight)),
            None => title,
        }
    }

    pub fn subtitle(
        self,
        subtitle: impl IntoReactive<SharedString>,
        muted: impl IntoReactive<AdaptiveColor>,
    ) -> Text {
        text(subtitle)
            .text_size(px(self.subtitle_size))
            .text_color(muted)
            .number_of_lines(1)
    }

    pub fn tile<T: IntoReactive<AdaptiveColor>>(
        self,
        cover: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        subtitle: impl IntoReactive<SharedString>,
        [ink, muted]: [T; 2],
        details: Option<impl IntoElement>,
    ) -> View {
        let title = self.title(title, ink);
        view()
            .role(AccessibilityRole::Button)
            .flex_none()
            .gap(px(self.gap))
            .child(cover)
            .child(title)
            .child(
                view()
                    .flex_row()
                    .gap(px(4.))
                    .items_center()
                    .child(self.subtitle(subtitle, muted).flex_1().min_w_0())
                    .children(details),
            )
    }
}

#[derive(Clone, Copy)]
pub struct GridStyle {
    pub title_size: f32,
    pub title_line: f32,
    pub title_weight: u16,
    pub title_gap: f32,
    pub metadata_height: f32,
}

impl GridStyle {
    pub fn tile(
        self,
        cover: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        owner: impl IntoReactive<SharedString>,
        details: impl IntoElement,
    ) -> View {
        let metadata = tile_metadata(px(0.), px(self.metadata_height), px(0.))
            .child(tile_owner(owner, || 1., false, rgb(0)).flex_1().min_w_0())
            .child(details);
        video_tile().child(cover).child(
            tile_caption(
                title,
                move || TitleMetrics {
                    size: self.title_size,
                    line_height: self.title_line,
                    single_line: false,
                },
                FontWeight(self.title_weight),
                rgb(0),
                metadata,
            )
            .mt(px(self.title_gap)),
        )
    }
}

#[derive(Clone, Copy)]
pub struct FinishedStyle {
    pub max_width: f32,
    pub title_line: f32,
    pub metadata_line: f32,
}

impl FinishedStyle {
    pub fn labels(
        title: impl IntoReactive<SharedString>,
        metadata: impl IntoReactive<SharedString>,
        [title_size, metadata_size]: [f32; 2],
        [title_line, metadata_line]: [f32; 2],
    ) -> (Text, Text) {
        let title = tile_title(
            text(title),
            move || TitleMetrics {
                size: title_size,
                line_height: title_line,
                single_line: false,
            },
            FontWeight::NORMAL,
            rgb(0xffffff),
        );
        let metadata = text(metadata)
            .number_of_lines(1)
            .text_size(px(metadata_size))
            .text_color(rgb(0xffffff).opacity(0.66))
            .h(px(metadata_line))
            .line_height(px(metadata_line));
        (title, metadata)
    }

    pub fn tile(
        self,
        cover: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        metadata: impl IntoReactive<SharedString>,
    ) -> View {
        let (title, metadata) = Self::labels(
            title,
            metadata,
            [12.25, 10.5],
            [self.title_line, self.metadata_line],
        );
        video_tile().child(cover).child(
            view()
                .w_full()
                .child(title)
                .child(metadata.mr(px(20.)))
                .px(px(7.))
                .py(px(3.5)),
        )
    }
}
