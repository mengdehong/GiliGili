use super::*;
use nsh_client::overlay::Style;
use settings::{Positioning, Sample};

impl Editor {
    pub(super) fn preview(self, subtitles: bool) -> View {
        settings::preview(self.shell.ui_ctx, subtitles, move |full| {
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
                f32::from(c.outline) * 0.65
            } else {
                f32::from(style.outline) / 15.
            };

            Sample {
                weight,
                size,
                stroke,
                position: match p.caption_position {
                    CaptionPosition::Top => Positioning::Top,
                    CaptionPosition::Raised => Positioning::Raised,
                    CaptionPosition::Bottom => Positioning::Bottom,
                    CaptionPosition::Custom(p) => Positioning::Custom(p),
                },
                side_margin: c.side_margin,
                bottom_margin: c.bottom_margin,
                opacity: if subtitles { c.opacity } else { style.opacity },
                line_height: style.line_height,
            }
        })
    }
}
