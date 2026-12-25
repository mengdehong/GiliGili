use nsh_core::prelude::*;

#[derive(Clone, Copy, PartialEq)]
pub struct VideoRow {
    pub stacked: bool,
    pub gap: f32,
    pub label_gap: f32,
}

impl VideoRow {
    pub fn new(stacked: bool, gap: f32, label_gap: f32) -> Self {
        Self {
            stacked,
            gap,
            label_gap,
        }
    }

    pub fn render(
        self,
        cover: impl IntoElement,
        title: impl IntoElement,
        subtitle: Option<impl IntoElement>,
        details: Option<impl IntoElement>,
    ) -> View {
        self.content(
            Some(cover),
            view()
                .gap(px(self.label_gap))
                .child(title)
                .children(subtitle)
                .children(details),
        )
    }

    pub fn content(self, cover: Option<impl IntoElement>, labels: View) -> View {
        view()
            .w_full()
            .role(AccessibilityRole::Button)
            .when(!self.stacked, |row| row.flex_row().items_center())
            .gap(px(self.gap))
            .children(cover)
            .child(
                labels
                    .min_w_0()
                    .when(!self.stacked, |labels| labels.flex_1()),
            )
    }
}
