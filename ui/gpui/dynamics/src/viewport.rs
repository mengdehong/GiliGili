use app_core::dynamics::DynamicId;
use gpui_kit::{ListAlignment, ListOffset, ListState, Pixels, px};

use ui_kit::ui::page::PaginationTrigger;

use super::{FeedRow, FeedRows};

pub(super) const PREFETCH: PaginationTrigger = PaginationTrigger::HalfViewportBeforeBottom;

#[derive(PartialEq, Eq)]
enum Identity {
    Post(DynamicId),
    Folded(String),
}

struct VisibleRow {
    position: usize,
    identity: Identity,
}

impl VisibleRow {
    fn new(position: usize, row: &FeedRow) -> Self {
        let identity = match row {
            FeedRow::Post(post) => Identity::Post(post.id),
            FeedRow::Folded(label) => Identity::Folded(label.clone()),
        };
        Self { position, identity }
    }
}

pub(super) struct Viewport {
    pub(super) state: ListState,
    overdraw: Pixels,
    rows: Vec<VisibleRow>,
    columns: usize,
    anchor_item: Option<usize>,
    projected_end: Option<usize>,
    pub(super) resume: Option<(DynamicId, f32)>,
}

impl Default for Viewport {
    fn default() -> Self {
        let overdraw = px(480.);
        Self {
            state: ListState::new(2, ListAlignment::Top, overdraw),
            overdraw,
            rows: Vec::new(),
            columns: 1,
            anchor_item: None,
            projected_end: None,
            resume: None,
        }
    }
}

impl Viewport {
    pub(super) fn reserve_prefetch(&mut self, height: Pixels) -> bool {
        let needed = PREFETCH.virtual_list_overdraw(height);
        if needed <= self.overdraw || self.state.is_scrollbar_dragging() {
            return false;
        }
        self.overdraw = needed.max(self.overdraw * 1.5);
        let anchor = self.state.logical_scroll_top();
        self.state = ListState::new(self.state.item_count(), ListAlignment::Top, self.overdraw);
        self.state.scroll_to(anchor);
        true
    }

    pub(super) fn prefetch_images(
        &self,
        items: &FeedRows,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) {
        let viewport = self.state.viewport_bounds();
        if viewport.is_empty() {
            return;
        }
        for row in self.state.logical_scroll_top().item_ix..=self.row_count() {
            let Some(bounds) = self.state.bounds_for_item(row) else {
                break;
            };
            if bounds.top() > viewport.bottom() + self.overdraw {
                break;
            }
            for position in self.positions(row) {
                if let Some(FeedRow::Post(post)) = items.get(position) {
                    for images in post.list_images() {
                        images.prefetch(bounds, viewport, window, cx);
                    }
                }
            }
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.projected_end = None;
    }

    pub(super) fn reset(&mut self) {
        self.resume = None;
        self.anchor_item = None;
        self.state.reset(2);
        self.rows.clear();
        self.invalidate();
    }

    pub(super) fn anchor(&self) -> Option<(DynamicId, f32)> {
        let offset = self.state.logical_scroll_top();
        let row = self.rows.get(self.anchored_item(offset.item_ix)?)?;
        match row.identity {
            Identity::Post(id) => Some((id, offset.offset_in_item.into())),
            Identity::Folded(_) => None,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn row_count(&self) -> usize {
        self.len().div_ceil(self.columns)
    }

    fn anchored_item(&self, row: usize) -> Option<usize> {
        let first = row.checked_sub(1)? * self.columns;
        (first < self.len()).then(|| {
            self.anchor_item
                .filter(|&item| (first..first + self.columns).contains(&item))
                .unwrap_or(first)
        })
    }

    fn restore_item(&mut self, index: usize, offset_in_item: gpui_kit::Pixels) {
        self.anchor_item = Some(index);
        let offset = ListOffset { item_ix: index / self.columns + 1, offset_in_item };
        if self.state.logical_scroll_top() != offset {
            self.state.scroll_to(offset);
        }
    }

    pub(super) fn set_columns(&mut self, columns: usize) {
        let columns = columns.max(1);
        if columns == self.columns {
            return;
        }
        let anchor = self.state.logical_scroll_top();
        let index = self.anchored_item(anchor.item_ix);
        let old_count = self.row_count();
        self.columns = columns;
        self.state.splice(1..old_count + 1, self.row_count());
        if let Some(index) = index {
            self.restore_item(index, anchor.offset_in_item);
        }
    }

    pub(super) fn positions(&self, row: usize) -> impl Iterator<Item = usize> + '_ {
        let start = row.checked_sub(1).map_or(self.len(), |index| index * self.columns);
        self.rows
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take(self.columns)
            .map(|row| row.position)
    }

    #[cfg(test)]
    pub(super) fn position(&self, row: usize) -> Option<usize> {
        self.positions(row).next()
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
                let previous = self.len();
                let status = self.row_count() + 1;
                self.rows.extend(added(start));
                let filled_row = previous != self.len() && !previous.is_multiple_of(self.columns);
                self.state.remeasure_items(status - usize::from(filled_row)..status + 1);
                let count = self.row_count() + 1 - status;
                if count > 0 {
                    self.state.splice(status..status, count);
                }
            }
        } else {
            self.replace(added(0).collect());
        }
        if end > 0
            && let Some((id, offset)) = self.resume.take()
            && let Some(index) = self.rows.iter().position(|row| row.identity == Identity::Post(id))
        {
            self.restore_item(index, px(offset));
        }
    }

    fn replace(&mut self, rows: Vec<VisibleRow>) {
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
            let anchored = self
                .anchored_item(anchor.item_ix)
                .and_then(|index| self.rows.get(index))
                .and_then(|old| {
                    rows.binary_search_by_key(&old.position, |row| row.position)
                        .ok()
                        .filter(|&index| rows[index].identity == old.identity)
                        .or_else(|| rows.iter().position(|row| row.identity == old.identity))
                });
            let kept = if self.len() % self.columns == rows.len() % self.columns {
                self.row_count() - (self.len() - suffix).div_ceil(self.columns)
            } else {
                0
            };
            let first = common / self.columns;
            self.state.splice(
                first + 1..self.row_count() + 1 - kept,
                rows.len().div_ceil(self.columns) - first - kept,
            );
            self.anchor_item = None;
            if let Some(index) = anchored {
                self.restore_item(index, anchor.offset_in_item);
            }
        }
        self.rows = rows;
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
    fn timeline_prefetches_at_half_a_tall_viewport_in_single_and_multi_column_modes() {
        use gpui_kit::{TestAppContext, TestDispatcher, div, list, point, prelude::*, size};
        use std::{cell::Cell, rc::Rc};
        use ui_kit::ui::page::on_virtual_list_near_bottom;

        struct Timeline {
            state: ListState,
            header: f32,
            footer: f32,
            called: Rc<Cell<bool>>,
        }
        impl Render for Timeline {
            fn render(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                let last = self.state.item_count() - 1;
                let (header, footer) = (self.header, self.footer);
                let called = self.called.clone();
                let rows = list(self.state.clone(), move |index, _, _| {
                    let h = match index {
                        0 => header,
                        i if i == last => footer,
                        _ => 300.,
                    };
                    div().h(px(h)).into_any_element()
                });
                on_virtual_list_near_bottom(
                    div().size_full().child(rows.size_full()),
                    &self.state,
                    PREFETCH,
                    move |_| called.set(true),
                )
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let cx = app.add_empty_window();
        for columns in [1, 3] {
            for (height, expected) in [(300., false), (299., true)] {
                let mut viewport = Viewport::default();
                let mut items = FeedRows::default();
                append(&mut items, 0..3 * columns);
                viewport.reserve_prefetch(px(1400.));
                viewport.set_columns(columns);
                viewport.sync(&items, |_| true);
                let signal = Rc::new(Cell::new(false));
                let mut draw = |viewport: &Viewport, footer| {
                    let timeline = cx.update(|_, cx| {
                        cx.new(|_| Timeline {
                            state: viewport.state.clone(),
                            header: height,
                            footer,
                            called: signal.clone(),
                        })
                    });
                    cx.draw(point(px(0.), px(0.)), size(px(900.), px(1400.)), |_, _| {
                        timeline.clone().into_any_element()
                    });
                };
                draw(&viewport, 64.);
                assert!(signal.replace(false));
                append(&mut items, 3 * columns..6 * columns);
                viewport.sync(&items, |_| true);
                draw(&viewport, 1.);
                assert_eq!(signal.replace(false), expected, "{columns} columns, height {height}");
                append(&mut items, 6 * columns..12 * columns);
                viewport.sync(&items, |_| true);
                draw(&viewport, 1.);
                assert!(!signal.get());
            }
        }
    }

    #[test]
    fn growing_prefetch_keeps_the_current_row_and_waits_for_scrollbar_release() {
        let mut viewport = Viewport::default();
        let mut items = FeedRows::default();
        append(&mut items, 0..40);
        viewport.sync(&items, |_| true);
        let anchor = ListOffset { item_ix: 20, offset_in_item: px(37.) };
        viewport.state.scroll_to(anchor);
        viewport.state.scrollbar_drag_started();
        assert!(!viewport.reserve_prefetch(px(1600.)));
        viewport.state.scrollbar_drag_ended();
        assert!(viewport.reserve_prefetch(px(1600.)));
        assert_eq!(viewport.state.logical_scroll_top(), anchor);
        assert_eq!(viewport.state.item_count(), 42);
        assert!(!viewport.reserve_prefetch(px(900.)));
    }

    #[test]
    fn reflow_preserves_the_reading_position_and_groups_in_source_order() {
        let mut viewport = Viewport::default();
        let mut items = FeedRows::default();
        append(&mut items, 0..13);
        viewport.sync(&items, |_| true);
        let offset = ListOffset { item_ix: 8, offset_in_item: px(37.) };
        viewport.state.scroll_to(offset);
        viewport.set_columns(3);
        assert_eq!(viewport.state.item_count(), 7);
        assert_eq!(viewport.positions(3).collect::<Vec<_>>(), [6, 7, 8]);
        assert_eq!(viewport.positions(5).collect::<Vec<_>>(), [12]);
        assert_eq!(viewport.state.logical_scroll_top().item_ix, 3);
        viewport.set_columns(1);
        assert_eq!(viewport.state.logical_scroll_top(), offset);
    }

    #[test]
    fn duplicate_folded_labels_keep_their_positions_across_append_and_reflow() {
        let mut viewport = Viewport::default();
        viewport.set_columns(2);
        let mut rows = FeedRows::default();
        rows.extend(vec![FeedItem::Folded("展开更多".into()), FeedItem::Folded("展开更多".into())]);
        viewport.sync(&rows, |_| true);
        rows.extend(vec![FeedItem::Folded("展开更多".into())]);
        viewport.sync(&rows, |_| true);
        assert_eq!(viewport.len(), 3);
        assert_eq!(viewport.positions(1).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(viewport.position(2), Some(2));

        let offset = ListOffset { item_ix: 2, offset_in_item: px(12.) };
        viewport.state.scroll_to(offset);
        viewport.set_columns(1);
        assert_eq!(viewport.state.logical_scroll_top(), ListOffset { item_ix: 3, ..offset });
        assert_eq!(viewport.position(3), Some(2));
    }

    #[test]
    fn partial_rows_fill_before_the_footer_moves() {
        let mut viewport = Viewport::default();
        viewport.set_columns(2);
        let mut items = FeedRows::default();
        append(&mut items, 0..3);
        viewport.sync(&items, |_| true);
        assert_eq!(viewport.state.item_count(), 4);
        append(&mut items, 3..4);
        viewport.sync(&items, |_| true);
        assert_eq!(viewport.positions(2).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(viewport.state.item_count(), 4);
        append(&mut items, 4..7);
        viewport.sync(&items, |_| true);
        assert_eq!(viewport.state.item_count(), 6);
        viewport.invalidate();
        viewport.sync(&items, |row| matches!(row, FeedRow::Folded(label) if label != "1"));
        assert_eq!(viewport.state.item_count(), 5);
        assert_eq!(viewport.positions(1).collect::<Vec<_>>(), [0, 2]);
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
}
