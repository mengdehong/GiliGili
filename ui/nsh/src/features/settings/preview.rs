use super::*;
use mobile_client::overlay::Style;
use nsh_core::TextShadow;

impl Editor {
    pub(super) fn preview(self, subtitles: bool) -> View {
        let panel = move |full| {
            let ctx = self.shell.ui_ctx;
            view()
                .flex_1()
                .min_w_0()
                .h(move || px(if ctx.get().is_tv() { 156. } else { 118. }))
                .rounded(px(tokens::radius::MD))
                .overflow_hidden()
                .bg_linear_to_b()
                .gradient_from(rgb(0x344957))
                .gradient_via(rgb(0x7993a2))
                .gradient_to(rgb(0x344552))
                .child(dynamic(move || {
                    let p = self.shell.preferences.get();
                    let style = Style::new(&p.danmaku, full);
                    let c = p.caption_style;
                    let scale = if subtitles {
                        p.caption_scales().current(full)
                    } else {
                        style.scale
                    };
                    let weight = if subtitles { c.weight } else { style.weight };
                    let size = f32::from(scale) * (if full { 0.19 } else { 0.16 });
                    let stroke = if subtitles {
                        f32::from(c.outline)
                    } else {
                        f32::from(style.outline) / 15.
                    };
                    let lines = if subtitles {
                        "晴空下的风景"
                    } else {
                        "前方高能！"
                    };
                    let sample = text(lines)
                        .number_of_lines(1)
                        .font_weight(FontWeight(weight))
                        .text_size(px(size))
                        .text_color(rgb(0xffffff))
                        .text_shadow(
                            [(0., 1.), (0., -1.), (1., 0.), (-1., 0.)]
                                .into_iter()
                                .filter(|_| stroke > 0.)
                                .map(|(x, y)| TextShadow {
                                    offset_x: px(x * stroke),
                                    offset_y: px(y * stroke),
                                    color: rgb(0).into(),
                                    radius: px(0.),
                                }),
                        );
                    let mut row = view().absolute().left_0().right_0().items_center();
                    if subtitles {
                        let margin = Percentage(f32::from(c.bottom_margin) / 100. + 0.05);
                        row = match p.caption_position {
                            CaptionPosition::Top => row.top(margin),
                            CaptionPosition::Raised => row.bottom(Percentage(margin.0 + 0.18)),
                            CaptionPosition::Bottom => row.bottom(margin),
                            CaptionPosition::Custom(percent) => {
                                let measured = signal(size * 1.2 + 6.);
                                row.on_layout(move |bounds: &Bounds<Points>| {
                                    measured.set(bounds.size.height.0)
                                })
                                .top(move || {
                                    let height = if ctx.get().is_tv() { 156. } else { 118. };
                                    let inset = height * f32::from(c.bottom_margin) / 100.;
                                    let span = (height - measured.get() - 2. * inset).max(0.);
                                    px(inset + span * f32::from(percent) / 100.)
                                })
                            }
                        };
                        row.px(Percentage(f32::from(c.side_margin) / 100.)).child(
                            view()
                                .max_w_full()
                                .rounded(px(4.))
                                .px(px(7.))
                                .py(px(3.))
                                .bg(rgb(0).opacity(f32::from(c.opacity) / 100.))
                                .child(sample),
                        )
                    } else {
                        row.top(px(12.))
                            .opacity(f32::from(style.opacity) / 100.)
                            .child(sample)
                            .child(
                                view()
                                    .mt(px((f32::from(style.line_height) / 10. - 1.) * size))
                                    .child(
                                        text("好精彩")
                                            .font_weight(FontWeight(weight))
                                            .text_color(rgb(0xffe49a))
                                            .text_size(px(size)),
                                    ),
                            )
                    }
                }))
                .child(
                    view()
                        .absolute()
                        .top(px(6.))
                        .left(px(7.))
                        .rounded(px(4.))
                        .bg(rgb(0).opacity(0.45))
                        .px(px(5.))
                        .py(px(2.))
                        .child(
                            text(if full { "全屏" } else { "窗口" })
                                .text_color(rgb(0xffffff))
                                .text_size(px(11.)),
                        ),
                )
        };
        view()
            .test_id(if subtitles {
                "caption-preview"
            } else {
                "danmaku-preview"
            })
            .mt(px(tokens::space::MD))
            .flex_row()
            .w_full()
            .max_w(px(tokens::space::SETTINGS_MAX_WIDTH))
            .gap(px(tokens::space::SM))
            .child(panel(false))
            .child(panel(true))
    }
}
