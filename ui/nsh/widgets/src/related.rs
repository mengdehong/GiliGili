use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub struct RelatedStyle<T = Rgba> {
    pub scale: f32,
    pub ink: T,
    pub meta: T,
    pub gap: f32,
    pub inset: f32,
    pub menu: f32,
    pub owner_size: f32,
}

impl RelatedStyle {
    pub const fn desktop(ink: u32, meta: u32) -> Self {
        Self {
            scale: 1.,
            ink: rgb(ink),
            meta: rgb(meta),
            gap: 10.5,
            inset: 3.5,
            menu: 0.,
            owner_size: 12.25,
        }
    }
}

impl<T: IntoReactive<AdaptiveColor>> RelatedStyle<T> {
    pub fn row(
        self,
        cover: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        owner: impl IntoReactive<SharedString>,
    ) -> View {
        self.row_with_details(cover, title, Some(owner), None::<View>)
    }

    pub fn row_with_details(
        self,
        cover: impl IntoElement,
        title: impl IntoReactive<SharedString>,
        subtitle: Option<impl IntoReactive<SharedString>>,
        details: Option<impl IntoElement>,
    ) -> View {
        self.row_with_labels(
            cover,
            text(title).font_weight(FontWeight::MEDIUM),
            subtitle.map(text),
            details,
        )
    }

    pub fn row_with_labels(
        self,
        cover: impl IntoElement,
        title: Text,
        subtitle: Option<Text>,
        details: Option<impl IntoElement>,
    ) -> View {
        view()
            .flex_row()
            .items_center()
            .w_full()
            .gap(px(self.gap))
            .p(px(self.inset))
            .role(AccessibilityRole::Button)
            .child(cover)
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .gap(px(self.inset))
                    .child(
                        title
                            .number_of_lines(2)
                            .text_color(self.ink)
                            .text_size(px(14. * self.scale))
                            .line_height(px(22. * self.scale)),
                    )
                    .children(subtitle.map(|subtitle| {
                        subtitle
                            .text_size(px(self.owner_size * self.scale))
                            .text_color(self.meta)
                            .number_of_lines(1)
                            .mr(px(self.menu))
                    }))
                    .children(details),
            )
    }
}
