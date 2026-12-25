use nsh_core::prelude::*;

#[derive(Clone, Copy)]
pub struct RelatedMeta<T = Rgba> {
    pub scale: f32,
    pub badge_fill: T,
    pub badge_ink: T,
    pub meta: T,
    pub medium: bool,
}

impl<T: IntoReactive<AdaptiveColor>> RelatedMeta<T> {
    pub fn row(self, index: usize, badge: Option<String>, meta: Option<String>) -> Option<View> {
        if badge.is_none() && meta.is_none() {
            return None;
        }
        let scale = self.scale;
        let badge = badge.map(|label| {
            view()
                .flex_row()
                .items_center()
                .flex_none()
                .min_h(px(18. * scale))
                .px(px(4. * scale))
                .rounded(px(4. * scale))
                .bg(self.badge_fill)
                .child(
                    text(label)
                        .test_id(&format!("related-badge-{index}"))
                        .text_color(self.badge_ink)
                        .text_size(px(11. * scale))
                        .line_height(px(16. * scale)),
                )
        });
        let meta = meta.map(|label| {
            text(label)
                .test_id(&format!("related-meta-{index}"))
                .min_w_0()
                .flex_shrink_1()
                .truncate()
                .text_size(px(12.25 * scale))
                .line_height(px(22. * scale))
                .tabular_nums()
                .text_color(self.meta)
                .when(self.medium, |label| label.font_weight(FontWeight::MEDIUM))
        });
        Some(
            view()
                .flex_row()
                .items_center()
                .min_w_0()
                .gap(px(3.5 * scale))
                .children(badge)
                .children(meta),
        )
    }
}
