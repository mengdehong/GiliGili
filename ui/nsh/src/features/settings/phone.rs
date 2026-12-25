use super::*;
impl Editor {
    pub(super) fn phone(self) -> View {
        view()
            .flex_1()
            .min_h_0()
            .items_center()
            .child(
                view()
                    .w_full()
                    .max_w(px(298.))
                    .h(px(44.))
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .child(self.categories()),
            )
            .child(self.settings_body().w_full())
    }
}
