use super::*;
use nsh_core::TextShadow;

pub enum Positioning {
    Top,
    Raised,
    Bottom,
    Custom(u8),
}

pub struct Sample {
    pub weight: u16,
    pub size: f32,
    pub stroke: f32,
    pub position: Positioning,
    pub side_margin: u16,
    pub bottom_margin: u16,
    pub opacity: u16,
    pub line_height: u16,
}

pub fn preview(
    ctx: Memo<impl ControlContext>,
    subtitles: bool,
    sample: impl Fn(bool) -> Sample + Copy + 'static,
) -> View {
    let panel = move |full| {
        view()
            .flex_1()
            .min_w_0()
            .h(move || {
                px(if ctx.get().controls().layout == ControlLayout::Tv {
                    156.
                } else {
                    118.
                })
            })
            .rounded(px(tokens::radius::MD))
            .overflow_hidden()
            .bg_linear_to_b()
            .gradient_from(rgb(0x344957))
            .gradient_via(rgb(0x7993a2))
            .gradient_to(rgb(0x344552))
            .child(dynamic(move || {
                let sample = sample(full);
                let size = sample.size;
                let weight = sample.weight;
                let stroke = sample.stroke;
                let c = sample;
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
                    row = match c.position {
                        Positioning::Top => row.top(margin),
                        Positioning::Raised => row.bottom(Percentage(margin.0 + 0.18)),
                        Positioning::Bottom => row.bottom(margin),
                        Positioning::Custom(percent) => {
                            let measured = signal(size * 1.2 + 6.);
                            row.on_layout(move |bounds: &Bounds<Points>| {
                                measured.set(bounds.size.height.0)
                            })
                            .top(move || {
                                let height = if ctx.get().controls().layout == ControlLayout::Tv {
                                    156.
                                } else {
                                    118.
                                };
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
                            .px(px(8.))
                            .py(px(3.))
                            .bg(rgb(0).opacity(f32::from(c.opacity) / 100.))
                            .child(sample),
                    )
                } else {
                    row.top(px(12.))
                        .opacity(f32::from(c.opacity) / 100.)
                        .child(sample)
                        .child(
                            view()
                                .mt(px((f32::from(c.line_height) / 10. - 1.) * size))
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
        .max_w(px(WIDTH))
        .gap(px(tokens::space::SM))
        .child(panel(false))
        .child(panel(true))
}
pub fn parse_color(value: &str) -> Option<[u8; 3]> {
    let input = value.trim();
    let value = input.strip_prefix('#').unwrap_or(input);
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(value, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

pub(super) const SWATCH_WIDTH: f32 = 36.;

pub fn swatch(colors: impl Fn() -> (u32, u32, u32) + Copy + 'static) -> View {
    view()
        .flex_row()
        .flex_none()
        .w(px(SWATCH_WIDTH))
        .h(px(17.))
        .rounded(px(4.))
        .overflow_hidden()
        .border_1()
        .border_color(tokens::hairline)
        .bg(move || rgb(colors().0))
        .child(view().h_full().w(px(9.)).bg(move || rgb(colors().1)))
        .child(view().h_full().w(px(12.)).bg(move || rgb(colors().2)))
}
