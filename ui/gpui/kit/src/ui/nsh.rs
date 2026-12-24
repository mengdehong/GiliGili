use std::{cell::RefCell, sync::Arc};

use app_core::{VideoCard, pgc::RelatedSeason};
use gpui_kit::{Div, FontWeight, Pixels, Stateful, Window, div, prelude::*, rgb, white};
use ui_core::design;
use ui_nsh_widgets::{GridStyle, RailStyle};
pub use ui_nsh_widgets::{FinishedStyle, inline::GridCard};
use ui_nsh_widgets::inline::{
    Card, Row, finished_cards, grid_cards, rail_cards, related_rows, related_seasons,
};

use super::{Palette, caption, rem, tabular_numbers};

pub(crate) fn video_grid<'a>(labels: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Vec<GridCard>> {
    let style = GridStyle {
        title_size: design::CARD_TITLE,
        title_line: design::TITLE_LINE,
        title_weight: design::CARD_WEIGHT,
        title_gap: design::TITLE_GAP,
        metadata_height: design::METADATA_HEIGHT,
    };
    let grid = grid_cards(style, labels.map(|(title, owner)| (title.to_owned(), owner.to_owned())));
    if grid.is_none() {
        eprintln!("NSH 视频网格的布局或内容不匹配，已使用原生 GPUI 卡片。");
    }
    grid
}

pub(crate) fn media_rail(labels: impl Iterator<Item = (String, String)>) -> Option<Vec<GridCard>> {
    mount_rail(labels, 1)
}

fn mount_rail(
    labels: impl Iterator<Item = (String, String)>,
    title_lines: u32,
) -> Option<Vec<GridCard>> {
    let style = RailStyle {
        title_size: 12.25,
        title_lines,
        title_weight: Some(design::TITLE_WEIGHT),
        subtitle_size: 10.5,
        gap: 3.5,
    };
    let rail = rail_cards(style, labels);
    if rail.is_none() {
        eprintln!("NSH 横向卡片布局或内容不匹配，已使用原生 GPUI 卡片。");
    }
    rail
}

#[derive(Default)]
pub struct RailCache {
    slots: RefCell<[Option<Arc<GridCard>>; 32]>,
}

impl RailCache {
    pub fn get(
        &self,
        index: usize,
        title: &str,
        subtitle: &str,
        compact: bool,
    ) -> Option<Arc<GridCard>> {
        let lines = if compact { 2 } else { 1 };
        let mut slots = self.slots.borrow_mut();
        let position = index % slots.len();
        let slot = &mut slots[position];
        if let Some(tile) = slot
            && tile.title.text == title
            && tile.owner.text == subtitle
            && tile.title.max_lines == lines as usize
        {
            return Some(tile.clone());
        }
        *slot = mount_rail(std::iter::once((title.to_owned(), subtitle.to_owned())), lines)
            .and_then(|mut cards| cards.pop())
            .map(Arc::new);
        slot.clone()
    }
}

pub struct RelatedRows(Vec<Row>);

pub struct FinishedCards(Vec<Card>);

impl FinishedCards {
    pub fn mount(style: FinishedStyle, cards: impl Iterator<Item = (String, String)>) -> Option<Self> {
        let cards = finished_cards(style, cards);
        if cards.is_none() {
            eprintln!("NSH 片尾卡的布局或内容不匹配，已使用原生 GPUI 片尾卡。");
        }
        cards.map(Self)
    }

    pub fn estimated_bytes(&self) -> usize {
        std::mem::size_of_val(self.0.as_slice())
            + self
                .0
                .iter()
                .map(|card| card.title.text.len() + card.metadata.text.len())
                .sum::<usize>()
    }

    pub fn caption(&self, index: usize) -> Div {
        let card = &self.0[index];
        let title = &card.title;
        let meta = &card.metadata;
        div()
            .px(rem(card.inset[0]))
            .py(rem(card.inset[1]))
            .child(
                div()
                    .h(rem(title.max_lines as f32 * title.line_height))
                    .text_size(rem(title.size))
                    .line_height(rem(title.line_height))
                    .line_clamp(title.max_lines)
                    .child(title.text.clone()),
            )
            .child(
                div()
                    .h(rem(meta.line_height))
                    .text_size(rem(meta.size))
                    .pr(rem(card.menu))
                    .line_height(rem(meta.line_height))
                    .text_color(white().opacity(0.66))
                    .truncate()
                    .child(meta.text.clone()),
            )
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_reuses_only_unchanged_visible_captions() {
        let cache = RailCache::default();
        let first = cache.get(0, "第一讲", "正在检查文件…", false).unwrap();
        assert!(Arc::ptr_eq(&first, &cache.get(0, "第一讲", "正在检查文件…", false).unwrap()));
        let ready = cache.get(0, "第一讲", "已缓存", false).unwrap();
        assert_eq!(ready.owner.text, "已缓存");
        assert_eq!(first.owner.text, "正在检查文件…");
        assert_eq!(cache.get(0, "第一讲", "已缓存", true).unwrap().title.max_lines, 2);
        assert_eq!(cache.get(0, "第一讲", "已缓存", false).unwrap().title.max_lines, 1);
        assert_eq!(cache.get(0, "第二讲", "已缓存", false).unwrap().title.text, "第二讲");
        let progress = cache.get(0, "第二讲", "已观看 01:10", false).unwrap();
        assert_eq!(progress.owner.text, "已观看 01:10");
        let old = Arc::downgrade(&progress);
        drop(progress);
        for index in 1..=64 {
            assert!(cache.get(index, "同名", "文件不可用", false).is_some());
        }
        assert!(old.upgrade().is_none());
    }
}
