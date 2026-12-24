use app_core::VideoCard;
use gpui_kit::{Div, FontWeight, Stateful, Window, div, prelude::*, rgb};
use ui_nsh_widgets::inline::{Row, related_rows};

use super::{Palette, caption, rem, sidebar_cover, tabular_numbers};

pub struct RelatedRows(Vec<Row>);

impl RelatedRows {
    pub fn mount(cards: &[VideoCard]) -> Option<Self> {
        let rows = related_rows(cards.iter().map(|card| (card.title.clone(), card.owner.clone())))
            .filter(|rows| {
                rows.iter().zip(cards).all(|(row, card)| {
                    row.title.text == card.title
                        && row.owner.text == card.owner
                        && row.cover_size.iter().all(|&size| size > 0.)
                })
            });
        if rows.is_none() {
            eprintln!("NSH 推荐行的布局或内容与视频不匹配，已使用原生 GPUI 推荐行。");
        }
        rows.map(Self)
    }

    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of_val(self.0.as_slice())
            + self
                .0
                .iter()
                .map(|row| row.title.text.len() + row.owner.text.len())
                .sum::<usize>()
    }

    pub fn render(
        &self,
        tile: Stateful<Div>,
        index: usize,
        cover: Option<&String>,
        palette: Palette,
        window: &Window,
    ) -> Stateful<Div> {
        let row = &self.0[index];
        let [width, height] = row.cover_size.map(|size| rem(size).to_pixels(window.rem_size()));
        let weight = if palette.has_wallpaper() {
            palette.title_weight()
        } else {
            FontWeight(f32::from(row.title.weight))
        };
        tile.role(gpui_kit::accesskit::Role::Button)
            .gap(rem(row.cover_gap))
            .p(rem(row.inset))
            .child(sidebar_cover(cover, width, height, window))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(rem(row.label_gap))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .font_weight(weight)
                            .line_clamp(row.title.max_lines)
                            .text_ellipsis()
                            .text_size(rem(row.title.size))
                            .line_height(rem(row.title.line_height))
                            .child(row.title.text.clone()),
                    )
                    .child(
                        caption(palette)
                            .text_size(rem(row.owner.size))
                            .font_features(tabular_numbers())
                            .text_color(rgb(palette.meta))
                            .truncate()
                            .child(row.owner.text.clone()),
                    ),
            )
    }
}
