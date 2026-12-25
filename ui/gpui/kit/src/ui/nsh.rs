use std::{cell::RefCell, sync::Arc};

use gpui_kit::{Div, FontWeight, Window, div, prelude::*};
use ui_core::design;
use ui_nsh_widgets::{GridStyle, RailStyle};
pub use ui_nsh_widgets::inline::GridCard;
use ui_nsh_widgets::inline::{grid_cards, rail_cards};

use super::{Palette, rem};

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
    mount_rail(labels, 1, 3.5)
}

fn mount_rail(
    labels: impl Iterator<Item = (String, String)>,
    title_lines: u32,
    gap: f32,
) -> Option<Vec<GridCard>> {
    let style = RailStyle {
        title_size: 12.25,
        title_lines,
        title_weight: Some(design::TITLE_WEIGHT),
        subtitle_size: 10.5,
        gap,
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
        *slot = caption_card(slot.take(), title, subtitle, lines, 3.5);
        slot.clone()
    }
}

fn caption_card(
    previous: Option<Arc<GridCard>>,
    title: &str,
    subtitle: &str,
    lines: u32,
    gap: f32,
) -> Option<Arc<GridCard>> {
    if previous.as_ref().is_some_and(|tile| {
        tile.title.text == title
            && tile.owner.text == subtitle
            && tile.title.max_lines == lines as usize
            && tile.title_gap == gap
    }) {
        return previous;
    }
    let labels = std::iter::once((title.to_owned(), subtitle.to_owned()));
    mount_rail(labels, lines, gap)?.pop().map(Arc::new)
}

pub(super) fn rail_labels(tile: &GridCard, palette: Palette, subtitle: Div) -> (Div, Div) {
    let weight = if palette.has_wallpaper() {
        palette.title_weight()
    } else {
        FontWeight(f32::from(tile.title.weight))
    };
    (
        div()
            .text_size(rem(tile.title.size))
            .font_weight(weight)
            .child(tile.title.text.clone()),
        subtitle.text_size(rem(tile.owner.size)).child(tile.owner.text.clone()),
    )
}

pub(super) fn row_caption(
    title: &str,
    subtitle: &str,
    natural: bool,
    window: &mut Window,
    _cx: &gpui_kit::App,
) -> Option<Arc<GridCard>> {
    #[cfg(feature = "playback-test")]
    if crate::gallery::probe::reference(_cx) {
        return None;
    }
    window.with_global_id("nsh-row-caption".into(), |id, window| {
        window.with_element_state(id, |state: Option<Option<Arc<GridCard>>>, _| {
            let gap = if natural { 5. } else { 3.5 };
            let tile = caption_card(state.flatten(), title, subtitle, 2, gap);
            (tile.clone(), tile)
        })
    })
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
