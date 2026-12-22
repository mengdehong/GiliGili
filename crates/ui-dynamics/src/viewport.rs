use app_core::dynamics::DynamicId;
use gpui_kit::{ListAlignment, ListOffset, ListState, px};

use super::{FeedRow, FeedRows, masonry::Masonry};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum RowKey {
    Post(DynamicId),
    Folded(usize, String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    List,
    Masonry,
}

struct VisibleRow {
    position: usize,
    identity: RowKey,
}

impl VisibleRow {
    fn new(position: usize, row: &FeedRow) -> Self {
        let identity = match row {
            FeedRow::Post(post) => RowKey::Post(post.id),
            FeedRow::Folded(label) => RowKey::Folded(position, label.clone()),
        };
        Self { position, identity }
    }
}

pub(super) struct Viewport {
    state: ListState,
    pub(super) masonry: Masonry,
    mode: Mode,
    rows: Vec<VisibleRow>,
    projected_end: Option<usize>,
    pub(super) resume: Option<(DynamicId, f32)>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            state: ListState::new(2, ListAlignment::Top, px(480.)),
            masonry: Masonry::default(),
            mode: Mode::List,
            rows: Vec::new(),
            projected_end: None,
            resume: None,
        }
    }
}

impl Viewport {
    pub(super) fn invalidate(&mut self) {
        self.projected_end = None;
    }

    pub(super) fn reset(&mut self) {
        self.resume = None;
        self.state.reset(2);
        self.masonry.reset();
        self.rows.clear();
        self.invalidate();
    }

    pub(super) fn is_masonry(&self) -> bool {
        self.mode == Mode::Masonry
    }

    pub(super) fn active_state(&self) -> &ListState {
        match self.mode {
            Mode::List => &self.state,
            Mode::Masonry => &self.masonry.state,
        }
    }

    pub(super) fn remeasure(&self) {
        if self.mode == Mode::List {
            self.state.remeasure();
        }
    }

    pub(super) fn set_masonry(&mut self, enabled: bool) {
        let next = if enabled { Mode::Masonry } else { Mode::List };
        if self.mode == next {
            return;
        }
        let anchor = self.anchor().or(self.resume);
        self.mode = next;
        self.state.reset(2);
        self.masonry.reset();
        self.rows.clear();
        self.invalidate();
        self.resume = anchor;
    }

    pub(super) fn scroll_to_top(&self) {
        match self.mode {
            Mode::List => self.state.scroll_to(Default::default()),
            Mode::Masonry => self.masonry.scroll_to_top(),
        }
    }

    pub(super) fn anchor(&self) -> Option<(DynamicId, f32)> {
        match self.mode {
            Mode::Masonry => self.masonry.anchor(),
            Mode::List => {
                let offset = self.state.logical_scroll_top();
                let row = self.rows.get(offset.item_ix.checked_sub(1)?)?;
                match row.identity {
                    RowKey::Post(id) => Some((id, offset.offset_in_item.into())),
                    RowKey::Folded(..) => None,
                }
            }
        }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn position(&self, item_ix: usize) -> Option<usize> {
        self.rows.get(item_ix.checked_sub(1)?).map(|row| row.position)
    }

    pub(super) fn visible_row(&self, index: usize) -> Option<usize> {
        self.rows.get(index).map(|row| row.position)
    }

    pub(super) fn sync(&mut self, items: &FeedRows, allows: impl Fn(&FeedRow) -> bool) {
        let end = items.len();
        let added = |start| {
            items
                .iter_from(start)
                .filter(|(_, row)| allows(row))
                .map(|(position, row)| VisibleRow::new(position, row))
        };
        if let Some(start) = self.projected_end.replace(end) {
            if start != end {
                match self.mode {
                    Mode::List => {
                        let status = self.len() + 1;
                        self.rows.extend(added(start));
                        let count = self.len() + 1 - status;
                        if count > 0 {
                            self.state.splice(status..status, count);
                        }
                    }
                    Mode::Masonry => {
                        let rows: Vec<_> = added(start).collect();
                        let keys = rows.iter().map(|row| row.identity.clone()).collect();
                        self.rows.extend(rows);
                        self.masonry.extend_keys(keys);
                    }
                }
            }
        } else {
            self.replace(added(0).collect());
        }
        if end > 0
            && let Some((id, offset)) = self.resume.take()
            && let Some(index) = self.rows.iter().position(|row| row.identity == RowKey::Post(id))
        {
            match self.mode {
                Mode::List => {
                    self.state
                        .scroll_to(ListOffset { item_ix: index + 1, offset_in_item: px(offset) });
                }
                Mode::Masonry => self.masonry.request_anchor(id, offset),
            }
        }
    }

    fn replace(&mut self, rows: Vec<VisibleRow>) {
        match self.mode {
            Mode::Masonry => {
                let keys = rows.iter().map(|row| row.identity.clone()).collect();
                self.masonry.sync_keys(keys);
                self.rows = rows;
            }
            Mode::List => {
                let common = self
                    .rows
                    .iter()
                    .zip(&rows)
                    .take_while(|(a, b)| a.identity == b.identity)
                    .count();
                if common != self.len() || common != rows.len() {
                    let suffix = self.rows[common..]
                        .iter()
                        .rev()
                        .zip(rows[common..].iter().rev())
                        .take_while(|(a, b)| a.identity == b.identity)
                        .count();
                    let anchor = self.state.logical_scroll_top();
                    let anchored = anchor
                        .item_ix
                        .checked_sub(1)
                        .and_then(|index| self.rows.get(index))
                        .and_then(|old| {
                            rows.binary_search_by_key(&old.position, |row| row.position)
                                .ok()
                                .filter(|&index| rows[index].identity == old.identity)
                                .or_else(|| rows.iter().position(|row| row.identity == old.identity))
                        });
                    self.state
                        .splice(1 + common..1 + self.len() - suffix, rows.len() - common - suffix);
                    if let Some(index) = anchored {
                        let offset = ListOffset {
                            item_ix: index + 1,
                            offset_in_item: anchor.offset_in_item,
                        };
                        if self.state.logical_scroll_top() != offset {
                            self.state.scroll_to(offset);
                        }
                    }
                }
                self.rows = rows;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::dynamics::FeedItem;

    fn append(rows: &mut FeedRows, range: std::ops::Range<usize>) {
        rows.extend(range.map(|index| FeedItem::Folded(index.to_string())).collect());
    }

    #[test]
    fn appending_checks_only_new_rows_and_preserves_the_visible_offset() {
        let mut viewport = Viewport::default();
        let mut rows = FeedRows::default();
        append(&mut rows, 0..600);
        viewport.sync(&rows, |_| true);
        viewport.state.clone().with_uniform_item_height(px(100.));
        viewport
            .state
            .scroll_to(ListOffset { item_ix: 501, offset_in_item: px(37.) });
        append(&mut rows, 600..620);
        viewport.sync(&rows, |row| {
            assert!(matches!(row, FeedRow::Folded(label) if label.parse::<usize>().unwrap() >= 600));
            true
        });
        assert_eq!(
            viewport.state.logical_scroll_top(),
            ListOffset { item_ix: 501, offset_in_item: px(37.) }
        );
        assert_eq!(viewport.position(501), Some(500));
        assert_eq!(viewport.state.max_offset_for_scrollbar().y, px(60_200.));
    }

    #[test]
    fn filtering_preserves_the_visible_surviving_item() {
        let mut viewport = Viewport::default();
        let mut items = FeedRows::default();
        append(&mut items, 0..20);
        viewport.sync(&items, |_| true);
        viewport
            .state
            .scroll_to(ListOffset { item_ix: 11, offset_in_item: px(12.) });

        viewport.invalidate();
        viewport.sync(
            &items,
            |item| matches!(item, FeedRow::Folded(label) if label.parse::<usize>().unwrap() >= 5),
        );
        assert_eq!(viewport.position(1), Some(5));
        assert_eq!(
            viewport.state.logical_scroll_top(),
            ListOffset { item_ix: 6, offset_in_item: px(12.) }
        );
    }

    #[test]
    fn filtered_empty_pages_keep_a_renderable_header_and_status() {
        let mut viewport = Viewport::default();
        let mut rows = FeedRows::default();
        append(&mut rows, 0..20);
        viewport.sync(&rows, |_| false);
        assert_eq!(viewport.len(), 0);
        assert_eq!(viewport.state.item_count(), 2);
        append(&mut rows, 20..40);
        viewport.sync(&rows, |_| false);
        assert_eq!(viewport.len(), 0);
        assert_eq!(viewport.state.item_count(), 2);
        viewport.reset();
        assert_eq!(viewport.state.logical_scroll_top(), ListOffset::default());
    }

    #[test]
    fn appending_splices_before_the_anchored_status_row() {
        let mut viewport = Viewport::default();
        let mut rows = FeedRows::default();
        append(&mut rows, 0..3);
        viewport.sync(&rows, |_| true);
        viewport
            .state
            .scroll_to(ListOffset { item_ix: 4, offset_in_item: px(2.) });
        append(&mut rows, 3..5);
        viewport.sync(&rows, |_| true);
        assert_eq!(viewport.state.item_count(), 7);
        assert_eq!(
            viewport.state.logical_scroll_top(),
            ListOffset { item_ix: 6, offset_in_item: px(2.) }
        );
    }

    #[test]
    fn switching_layout_modes_uses_only_one_active_scroll_state() {
        let mut viewport = Viewport::default();
        let mut rows = FeedRows::default();
        append(&mut rows, 0..10);
        viewport.sync(&rows, |_| true);
        viewport.set_masonry(true);
        assert!(viewport.is_masonry());
        assert_eq!(viewport.len(), 0);
        viewport.sync(&rows, |_| true);
        assert_eq!(viewport.len(), 10);
        assert_eq!(viewport.active_state().item_count(), 1);
        assert_eq!(viewport.state.item_count(), 2);
        viewport.set_masonry(false);
        assert!(!viewport.is_masonry());
        assert_eq!(viewport.len(), 0);
        viewport.sync(&rows, |_| true);
        assert_eq!(viewport.len(), 10);
        assert_eq!(viewport.active_state().item_count(), 12);
    }

    #[test]
    fn duplicate_folded_labels_stay_aligned_in_masonry_mode() {
        let mut viewport = Viewport::default();
        viewport.set_masonry(true);
        let mut rows = FeedRows::default();
        rows.extend(vec![FeedItem::Folded("展开更多".into()), FeedItem::Folded("展开更多".into())]);
        viewport.sync(&rows, |_| true);
        rows.extend(vec![FeedItem::Folded("展开更多".into())]);
        viewport.sync(&rows, |_| true);
        assert_eq!(viewport.len(), 3);
        assert_eq!(viewport.visible_row(2), Some(2));
    }
}
