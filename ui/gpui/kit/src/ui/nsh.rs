use app_core::{VideoCard, pgc::RelatedSeason};
use gpui_kit::{Div, FontWeight, Pixels, Stateful, Window, div, prelude::*, rgb};
use ui_nsh_widgets::inline::{Row, related_rows, related_seasons};

use super::{Palette, caption, rem, tabular_numbers};

pub struct RelatedRows(Vec<Row>);

impl RelatedRows {
    pub fn mount(cards: &[VideoCard]) -> Option<Self> {
        Self::mounted(related_rows(
            cards.iter().map(|card| (card.title.clone(), card.owner.clone())),
        ))
    }

    pub fn seasons(cards: &[RelatedSeason]) -> Option<Self> {
        Self::mounted(related_seasons(cards.iter().map(|card| {
            (
                card.title.clone(),
                card.subtitle.clone(),
                card.rating_score.is_some() || card.stat.is_some() || card.badge.is_some(),
            )
        })))
    }

    fn mounted(rows: Option<Vec<Row>>) -> Option<Self> {
        if rows.is_none() {
            eprintln!("NSH 推荐行的布局或内容不匹配，已使用原生 GPUI 推荐行。");
        }
        rows.map(Self)
    }

    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of_val(self.0.as_slice())
            + self
                .0
                .iter()
                .map(|row| row.title.text.len() + row.subtitle.as_ref().map_or(0, |s| s.text.len()))
                .sum::<usize>()
    }

    pub fn render(
        &self,
        tile: Stateful<Div>,
        index: usize,
        palette: Palette,
        window: &Window,
        cover: impl FnOnce(Pixels, Pixels) -> Div,
        details: Option<Div>,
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
            .child(cover(width, height))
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
                    .children(row.subtitle.as_ref().map(|subtitle| {
                        caption(palette)
                            .text_size(rem(subtitle.size))
                            .font_features(tabular_numbers())
                            .text_color(rgb(palette.meta))
                            .truncate()
                            .child(subtitle.text.clone())
                    }))
                    .children(details.filter(|_| row.details)),
            )
    }
}
