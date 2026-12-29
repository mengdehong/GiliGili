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
        .number_of_lines(move || if metrics().single_line { 1_u32 } else { 2 })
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
    fn title_line(self) -> f32 {
        self.title_size + 6.
    }

    pub fn title_height(self) -> f32 {
        self.title_line() * self.title_lines as f32
    }

    pub fn metadata_height(self) -> f32 {
        (self.subtitle_size + 6.).max(22.)
    }

    pub fn caption_height(self) -> f32 {
        self.title_height() + self.metadata_height() + 2. * self.gap
    }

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
        self.tile_with_caption_opacity(cover, title, subtitle, [ink, muted], details, None)
    }

    pub fn tile_with_caption_opacity<T: IntoReactive<AdaptiveColor>>(
        self,
        cover: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        subtitle: impl IntoReactive<SharedString>,
        [ink, muted]: [T; 2],
        details: Option<impl IntoElement>,
        caption_opacity: Option<AnimatedValue>,
    ) -> View {
        let title = self
            .title(title, ink)
            .line_height(px(self.title_line()))
            .h(px(self.title_height()));
        let metadata = view()
            .h(px(self.metadata_height()))
            .flex_row()
            .gap(px(4.))
            .items_center()
            .child(self.subtitle(subtitle, muted).flex_1().min_w_0())
            .children(details);
        if let Some(opacity) = caption_opacity {
            view()
                .role(AccessibilityRole::Button)
                .flex_none()
                .gap(px(self.gap))
                .child(cover)
                .child(
                    view()
                        .w_full()
                        .gap(px(self.gap))
                        .bind_opacity(&opacity)
                        .child(title)
                        .child(metadata),
                )
        } else {
            crate::MediaRail::tile(self.gap, cover, title, metadata)
        }
    }
}
