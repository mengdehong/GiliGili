use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, EntityId, GlobalElementId,
    InspectorElementId, LayoutId, ListAlignment, ListOffset, ListState, Pixels, Style, Window, point,
    px, relative, size,
};

use super::viewport::RowKey;

pub(super) const FEED_CARD_MIN_WIDTH: f32 = 320.;
pub(super) const FEED_CARD_PADDING: f32 = 14.;
const FEED_CARD_BORDER: f32 = 1.;
const FEED_CARD_GAP: f32 = 12.;
const CARD_ESTIMATE: f32 = 360.;
const FOLDED_ESTIMATE: f32 = 56.;
const PRELOAD_OVERSCAN: f32 = 360.;
const HEIGHT_EPSILON: f32 = 0.05;

pub(super) struct CardMetrics {
    pub(super) columns: usize,
    pub(super) width: f32,
    pub(super) gap: f32,
}

pub(super) fn feed_card_metrics(available: f32, scale: f32) -> CardMetrics {
    let gap = FEED_CARD_GAP * scale;
    let minimum = FEED_CARD_MIN_WIDTH * scale;
    let columns = ((available + gap) / (minimum + gap)).floor().clamp(1., u16::MAX as f32) as usize;
    let width = ((available - gap * (columns - 1) as f32) / columns as f32).max(1.);
    CardMetrics { columns, width, gap }
}

pub(super) fn card_content_width(card_width: f32, scale: f32) -> f32 {
    (card_width - 2. * (FEED_CARD_PADDING * scale + FEED_CARD_BORDER)).max(1.)
}

#[derive(Clone, Copy)]
struct Placement {
    column: usize,
    top: f32,
    height: f32,
}

struct Inner {
    width: f32,
    scale: f32,
    columns: usize,
    column_width: f32,
    gap: f32,
    keys: Vec<RowKey>,
    heights: HashMap<RowKey, f32>,
    assigned: HashMap<RowKey, usize>,
    placements: Vec<Placement>,
    columns_items: Vec<Vec<usize>>,
    ends: Vec<f32>,
    positions: HashMap<RowKey, usize>,
    total_height: f32,
    last_scroll: f32,
    pending: Option<(RowKey, f32)>,
    dirty: bool,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            width: 0.,
            scale: 1.,
            columns: 0,
            column_width: 0.,
            gap: 0.,
            keys: Vec::new(),
            heights: HashMap::new(),
            assigned: HashMap::new(),
            placements: Vec::new(),
            columns_items: Vec::new(),
            ends: Vec::new(),
            positions: HashMap::new(),
            total_height: 0.,
            last_scroll: 0.,
            pending: None,
            dirty: true,
        }
    }
}

impl Inner {
    fn estimate(&self, key: &RowKey) -> f32 {
        match key {
            RowKey::Post(_) => CARD_ESTIMATE * self.scale,
            RowKey::Folded(..) => FOLDED_ESTIMATE * self.scale,
        }
    }

    fn anchor_at(&self, scroll: f32) -> Option<(RowKey, f32)> {
        let mut best: Option<(usize, f32)> = None;
        if self.columns_items.is_empty() {
            return None;
        }
        for items in &self.columns_items {
            let start = items.partition_point(|&index| {
                let placement = &self.placements[index];
                placement.top + placement.height <= scroll
            });
            if let Some(&index) = items.get(start) {
                let top = self.placements[index].top;
                if best.is_none_or(|(_, candidate)| top < candidate) {
                    best = Some((index, top));
                }
            }
        }
        if best.is_none() {
            best = self
                .columns_items
                .iter()
                .filter_map(|items| items.last().copied())
                .map(|index| (index, self.placements[index].top))
                .max_by(|a, b| a.1.total_cmp(&b.1));
        }
        let (index, top) = best?;
        let key = self.keys.get(index)?;
        Some((key.clone(), scroll - top))
    }

    fn candidates(&self, min_top: f32, max_top: f32) -> Vec<usize> {
        let mut result = Vec::new();
        for items in &self.columns_items {
            if items.is_empty() {
                continue;
            }
            let first = items.partition_point(|&index| self.placements[index].top <= min_top);
            let start = first.saturating_sub(1);
            for &index in &items[start..] {
                let placement = &self.placements[index];
                if placement.top > max_top {
                    break;
                }
                if placement.top + placement.height >= min_top {
                    result.push(index);
                }
            }
        }
        result.sort_unstable();
        result
    }

    fn layout(&mut self, width: f32, scale: f32, scroll: f32) {
        let metrics = feed_card_metrics(width, scale);
        let changed = self.columns != metrics.columns
            || (self.column_width - metrics.width).abs() > 0.01
            || (self.gap - metrics.gap).abs() > 0.01
            || (self.scale - scale).abs() > 0.001
            || (self.width - width).abs() > 0.01;
        if !changed && !self.dirty {
            return;
        }
        if changed {
            let anchor = if self.columns > 0 {
                self.anchor_at(scroll)
            } else {
                None
            };
            let columns_changed = self.columns != metrics.columns;
            if self.columns > 0 && (self.scale - scale).abs() > 0.001 {
                let ratio = scale / self.scale;
                for height in self.heights.values_mut() {
                    *height = (*height * ratio).max(1.);
                }
            }
            self.width = width;
            self.scale = scale;
            self.columns = metrics.columns;
            self.column_width = metrics.width;
            self.gap = metrics.gap;
            if columns_changed {
                self.assigned.clear();
            }
            self.dirty = true;
            if self.pending.is_none()
                && let Some(anchor) = anchor
                && self.positions.contains_key(&anchor.0)
            {
                self.pending = Some(anchor);
            }
        }
        if self.dirty {
            self.recompute();
        }
    }

    fn recompute(&mut self) {
        let columns = self.columns.max(1);
        let mut ends = vec![0.0_f32; columns];
        let mut columns_items = vec![Vec::new(); columns];
        let mut placements = Vec::with_capacity(self.keys.len());
        let mut positions = HashMap::with_capacity(self.keys.len());
        for (index, key) in self.keys.iter().enumerate() {
            positions.insert(key.clone(), index);
            let column = match self.assigned.get(key).copied() {
                Some(column) if column < columns => column,
                _ => {
                    let column = ends
                        .iter()
                        .enumerate()
                        .min_by(|a, b| a.1.total_cmp(b.1))
                        .map_or(0, |(index, _)| index);
                    self.assigned.insert(key.clone(), column);
                    column
                }
            };
            let height = self.heights.get(key).copied().unwrap_or_else(|| self.estimate(key));
            let top = ends[column];
            placements.push(Placement { column, top, height });
            columns_items[column].push(index);
            ends[column] = top + height + self.gap;
        }
        self.placements = placements;
        self.columns_items = columns_items;
        self.ends = ends;
        self.positions = positions;
        let total = self.ends.iter().copied().fold(0.0_f32, f32::max);
        self.total_height = if total > 0. { total - self.gap } else { 0. };
        self.dirty = false;
    }

    fn append_keys(&mut self, keys: Vec<RowKey>) {
        if keys.is_empty() {
            return;
        }
        if self.columns == 0 || self.columns_items.len() != self.columns {
            for key in keys {
                debug_assert!(!self.positions.contains_key(&key), "duplicate masonry key: {key:?}");
                if self.positions.contains_key(&key) {
                    continue;
                }
                let index = self.keys.len();
                self.positions.insert(key.clone(), index);
                self.keys.push(key);
            }
            self.dirty = true;
            return;
        }
        for key in keys {
            debug_assert!(!self.positions.contains_key(&key), "duplicate masonry key: {key:?}");
            if self.positions.contains_key(&key) {
                continue;
            }
            let index = self.keys.len();
            self.positions.insert(key.clone(), index);
            self.keys.push(key.clone());
            let columns = self.columns.max(1);
            let column = self
                .assigned
                .get(&key)
                .copied()
                .filter(|column| *column < columns)
                .unwrap_or_else(|| {
                    self.ends
                        .iter()
                        .enumerate()
                        .min_by(|a, b| a.1.total_cmp(b.1))
                        .map_or(0, |(index, _)| index)
                });
            self.assigned.insert(key.clone(), column);
            let height = self.heights.get(&key).copied().unwrap_or_else(|| self.estimate(&key));
            let top = self.ends[column];
            self.placements.push(Placement { column, top, height });
            self.columns_items[column].push(index);
            self.ends[column] = top + height + self.gap;
        }
        let total = self.ends.iter().copied().fold(0.0_f32, f32::max);
        self.total_height = if total > 0. { total - self.gap } else { 0. };
        self.dirty = false;
    }

    fn set_height(&mut self, index: usize, height: f32) -> bool {
        let Some(key) = self.keys.get(index).cloned() else {
            return false;
        };
        self.heights.insert(key, height);
        let old = self.placements[index].height;
        let delta = height - old;
        if delta.abs() <= HEIGHT_EPSILON {
            return false;
        }
        self.placements[index].height = height;
        let column = self.placements[index].column;
        let start = self.columns_items[column].partition_point(|candidate| *candidate <= index);
        for &next in &self.columns_items[column][start..] {
            self.placements[next].top += delta;
        }
        self.ends[column] += delta;
        let total = self.ends.iter().copied().fold(0.0_f32, f32::max);
        self.total_height = if total > 0. { total - self.gap } else { 0. };
        true
    }
}

#[derive(Clone)]
pub(super) struct Masonry {
    pub(super) state: ListState,
    inner: Rc<RefCell<Inner>>,
}

impl Default for Masonry {
    fn default() -> Self {
        Self {
            state: ListState::new(1, ListAlignment::Top, px(480.)),
            inner: Rc::new(RefCell::new(Inner::default())),
        }
    }
}

impl Masonry {
    fn scroll_top(&self) -> f32 {
        f32::from(self.state.logical_scroll_top().offset_in_item.max(px(0.)))
    }

    pub(super) fn sync_keys(&self, keys: Vec<RowKey>) {
        let mut inner = self.inner.borrow_mut();
        if inner.keys == keys {
            return;
        }
        if keys.starts_with(&inner.keys) {
            let appended = keys[inner.keys.len()..].to_vec();
            inner.append_keys(appended);
            return;
        }
        let anchor = if inner.columns > 0 {
            inner.anchor_at(self.scroll_top())
        } else {
            None
        };
        let present: HashSet<_> = keys.iter().cloned().collect();
        inner.heights.retain(|key, _| present.contains(key));
        inner.assigned.retain(|key, _| present.contains(key));
        inner.keys = keys;
        inner.positions = inner
            .keys
            .iter()
            .enumerate()
            .map(|(index, key)| (key.clone(), index))
            .collect();
        inner.dirty = true;
        if inner.pending.is_none()
            && let Some(anchor) = anchor
            && present.contains(&anchor.0)
        {
            inner.pending = Some(anchor);
        }
        if inner.columns > 0 {
            inner.recompute();
        }
    }

    pub(super) fn extend_keys(&self, keys: Vec<RowKey>) {
        if keys.is_empty() {
            return;
        }
        self.inner.borrow_mut().append_keys(keys);
    }

    pub(super) fn request_anchor(&self, id: app_core::dynamics::DynamicId, offset: f32) {
        self.inner.borrow_mut().pending = Some((RowKey::Post(id), offset));
    }

    pub(super) fn anchor(&self) -> Option<(app_core::dynamics::DynamicId, f32)> {
        let inner = self.inner.borrow();
        let (key, offset) = inner.anchor_at(self.scroll_top())?;
        match key {
            RowKey::Post(id) => Some((id, offset)),
            RowKey::Folded(..) => None,
        }
    }

    pub(super) fn scroll_to_top(&self) {
        self.state.scroll_to(Default::default());
        self.inner.borrow_mut().pending = None;
    }

    pub(super) fn reset(&self) {
        self.state.reset(1);
        *self.inner.borrow_mut() = Inner::default();
    }

    pub(super) fn element(
        &self,
        view: EntityId,
        width: f32,
        scale: f32,
        build: Rc<Builder>,
    ) -> MasonryGrid {
        MasonryGrid { view, masonry: self.clone(), width, scale, build }
    }
}

pub(super) type Builder = dyn Fn(usize, f32, &mut Window, &mut App) -> AnyElement;

pub(super) struct MasonryGrid {
    view: EntityId,
    masonry: Masonry,
    width: f32,
    scale: f32,
    build: Rc<Builder>,
}

impl Element for MasonryGrid {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let total = {
            let mut inner = self.masonry.inner.borrow_mut();
            let scroll = inner.last_scroll;
            inner.layout(self.width, self.scale, scroll);
            inner.total_height
        };
        let style = Style {
            size: size(relative(1.).into(), px(total).into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let viewport = window.content_mask().bounds;
        let visible = bounds.intersect(&viewport);
        if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
            let deferred = {
                let mut inner = self.masonry.inner.borrow_mut();
                inner.pending.take().and_then(|(key, offset)| {
                    let &position = inner.positions.get(&key)?;
                    Some((inner.placements[position].top + offset).max(0.))
                })
            };
            if let Some(target) = deferred {
                let state = self.masonry.state.clone();
                let view = self.view;
                window.defer(cx, move |_, cx| {
                    state.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(target) });
                    cx.notify(view);
                });
            }
            return Vec::new();
        }
        let scroll = f32::from((visible.top() - bounds.top()).max(px(0.)));
        let bottom = f32::from(visible.bottom() - bounds.top());
        let viewport_height = f32::from(visible.size.height);
        let overscan = PRELOAD_OVERSCAN * self.scale;
        let far_jump = {
            let mut inner = self.masonry.inner.borrow_mut();
            let target = inner.pending.as_ref().and_then(|(key, offset)| {
                let &position = inner.positions.get(key)?;
                let target = (inner.placements[position].top + offset).max(0.);
                ((target - scroll).abs() > viewport_height).then_some(target)
            });
            if target.is_some() {
                inner.pending = None;
            }
            target
        };
        if let Some(target) = far_jump {
            let state = self.masonry.state.clone();
            let view = self.view;
            window.defer(cx, move |_, cx| {
                state.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(target) });
                cx.notify(view);
            });
            return Vec::new();
        }
        let (candidates, old_anchor, column_width) = {
            let mut inner = self.masonry.inner.borrow_mut();
            inner.last_scroll = scroll;
            let candidates = inner.candidates(scroll - overscan, bottom + overscan);
            let old_anchor = inner.anchor_at(scroll);
            (candidates, old_anchor, inner.column_width)
        };
        let mut built = Vec::with_capacity(candidates.len());
        for index in candidates {
            let mut element = (self.build)(index, column_width, window, cx);
            let measured = element.layout_as_root(
                size(AvailableSpace::Definite(px(column_width)), AvailableSpace::MaxContent),
                window,
                cx,
            );
            built.push((index, element, f32::from(measured.height)));
        }

        let mut notify = false;
        let mut scroll_delta = px(0.);
        let mut deferred_scroll = None;
        let (positions, column_width, gap) = {
            let mut inner = self.masonry.inner.borrow_mut();
            let previous_scroll = scroll;
            let mut changed = false;
            for (index, _, height) in &built {
                changed |= inner.set_height(*index, *height);
            }
            if changed {
                notify = true;
            }
            if let Some((key, offset)) = inner.pending.take() {
                if let Some(&position) = inner.positions.get(&key) {
                    let target = (inner.placements[position].top + offset).max(0.);
                    if (target - previous_scroll).abs() > HEIGHT_EPSILON {
                        scroll_delta = px(previous_scroll - target);
                        deferred_scroll = Some(target);
                        notify = true;
                    }
                }
            } else if changed
                && let Some((key, offset)) = old_anchor
                && let Some(&position) = inner.positions.get(&key)
            {
                let target = (inner.placements[position].top + offset).max(0.);
                if (target - previous_scroll).abs() > HEIGHT_EPSILON {
                    scroll_delta = px(previous_scroll - target);
                    deferred_scroll = Some(target);
                    notify = true;
                }
            }
            let positions = built
                .iter()
                .map(|(index, _, _)| {
                    inner
                        .placements
                        .get(*index)
                        .map(|placement| (placement.column, placement.top))
                })
                .collect::<Vec<_>>();
            (positions, inner.column_width, inner.gap)
        };
        if let Some(target) = deferred_scroll {
            let state = self.masonry.state.clone();
            let view = self.view;
            window.defer(cx, move |_, cx| {
                state.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(target) });
                cx.notify(view);
            });
        } else if notify {
            let view = self.view;
            window.on_next_frame(move |_, cx| cx.notify(view));
        }
        let origin = point(bounds.origin.x, bounds.origin.y + scroll_delta);
        let mut elements = Vec::with_capacity(built.len());
        for ((_, mut element, _), position) in built.into_iter().zip(positions) {
            let Some((column, top)) = position else {
                continue;
            };
            let x = px(column as f32 * (column_width + gap));
            let y = px(top);
            element.prepaint_at(point(origin.x + x, origin.y + y), window, cx);
            elements.push(element);
        }
        elements
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        rows: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in rows {
            row.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_card_width_adapts_the_column_count_to_the_available_width() {
        for (available, columns) in [(300., 1), (660., 2), (1000., 3), (1480., 4), (1900., 5)] {
            let metrics = feed_card_metrics(available, 1.);
            assert_eq!(metrics.columns, columns, "available {available}");
            let used = metrics.width * columns as f32 + metrics.gap * (columns - 1) as f32;
            assert!((used - available).abs() < 0.01);
            if columns > 1 {
                assert!(metrics.width >= FEED_CARD_MIN_WIDTH);
            }
        }
    }

    #[test]
    fn columns_do_not_overlap_and_preserve_reading_order() {
        let mut inner = Inner::default();
        inner.keys = (0..11).map(|index| RowKey::Folded(index, index.to_string())).collect();
        inner.layout(1000., 1., 0.);
        for (index, key) in inner.keys.iter().enumerate() {
            inner.heights.insert(key.clone(), 80. + (index % 4) as f32 * 35.);
        }
        inner.recompute();
        for column in 0..inner.columns {
            let items: Vec<_> = inner.columns_items[column]
                .iter()
                .map(|&index| inner.placements[index])
                .collect();
            for pair in items.windows(2) {
                assert!(pair[1].top >= pair[0].top + pair[0].height + inner.gap - 0.01);
            }
        }
        let columns: Vec<_> = inner.placements.iter().map(|placement| placement.column).collect();
        assert!(columns.iter().take(inner.columns).copied().eq(0..inner.columns));
    }

    #[test]
    fn visible_candidates_are_bounded_to_the_viewport() {
        let mut inner = Inner::default();
        inner.keys = (0..5000)
            .map(|index| RowKey::Folded(index, index.to_string()))
            .collect();
        inner.layout(1480., 1., 0.);
        let candidates = inner.candidates(10_000., 10_800.);
        assert!(!candidates.is_empty());
        assert!(candidates.len() < 100, "built {} offscreen cards", candidates.len());
        for index in candidates {
            let placement = inner.placements[index];
            assert!(placement.top <= 10_800. + 0.01);
            assert!(placement.top + placement.height >= 10_000. - 0.01);
        }
    }

    #[test]
    fn anchor_tracks_the_topmost_visible_card_in_every_column() {
        let mut inner = Inner::default();
        inner.keys = (0..8).map(|index| RowKey::Folded(index, index.to_string())).collect();
        inner.layout(1000., 1., 0.);
        let mut heights = HashMap::new();
        for (index, key) in inner.keys.iter().enumerate() {
            heights.insert(key.clone(), if index == 0 { 400. } else { 100. });
        }
        inner.heights = heights;
        inner.recompute();
        let expected = inner.anchor_at(350.).unwrap();
        assert_eq!(expected.0, inner.keys[0]);
        assert!((expected.1 - 350.).abs() < 0.01);
        let resized = {
            let mut inner = Inner::default();
            inner.keys = (0..8).map(|index| RowKey::Folded(index, index.to_string())).collect();
            inner.layout(700., 1., 0.);
            inner
        };
        assert_eq!(resized.columns, 2);
        assert!(resized.total_height > 0.);
    }

    #[test]
    fn width_changes_keep_measured_heights_and_column_assignments_when_columns_match() {
        let mut inner = Inner::default();
        inner.keys = (0..6).map(|index| RowKey::Folded(index, index.to_string())).collect();
        inner.layout(1000., 1., 0.);
        let key = inner.keys[0].clone();
        inner.heights.insert(key.clone(), 300.);
        inner.recompute();
        let assigned_before = inner.assigned.clone();
        inner.layout(1050., 1., 0.);
        assert_eq!(inner.columns, 3);
        assert_eq!(inner.assigned, assigned_before);
        assert!((inner.heights[&key] - 300.).abs() < 0.01);
    }

    #[test]
    fn resizing_preserves_an_explicit_pending_anchor() {
        let mut inner = Inner::default();
        inner.keys = (0..6).map(|index| RowKey::Folded(index, index.to_string())).collect();
        inner.layout(1000., 1., 0.);
        inner.recompute();
        let pending = (inner.keys[4].clone(), 17.);
        inner.pending = Some(pending.clone());
        inner.layout(660., 1., 250.);
        assert_eq!(inner.pending, Some(pending));
    }

    #[test]
    fn appending_keys_keeps_existing_placements_and_adds_to_the_shortest_column() {
        let mut inner = Inner::default();
        inner.keys = (0..6).map(|index| RowKey::Folded(index, index.to_string())).collect();
        inner.layout(1000., 1., 0.);
        for (index, key) in inner.keys.iter().enumerate() {
            inner
                .heights
                .insert(key.clone(), if index % 2 == 0 { 300. } else { 120. });
        }
        inner.recompute();
        let before = inner.placements.clone();
        let before_total = inner.total_height;
        let shortest = inner
            .ends
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(index, _)| index)
            .unwrap();
        inner.append_keys((6..10).map(|index| RowKey::Folded(index, index.to_string())).collect());
        assert_eq!(inner.keys.len(), 10);
        assert_eq!(inner.placements.len(), 10);
        for (old, new) in before.iter().zip(&inner.placements) {
            assert_eq!(old.column, new.column);
            assert!((old.top - new.top).abs() < 0.01);
        }
        assert_eq!(inner.placements[6].column, shortest);
        assert!(inner.total_height > before_total);
    }

    #[test]
    fn masonry_virtualizes_and_builds_only_the_visible_cards() {
        use std::cell::RefCell;

        use gpui_kit::{
            Context, Render, TestAppContext, TestDispatcher, Window, component::Root, div, prelude::*,
            px,
        };
        use ui_kit::ui;

        struct View {
            masonry: Masonry,
            built: Rc<RefCell<Vec<usize>>>,
        }

        impl Render for View {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let state = self.masonry.state.clone();
                let masonry = self.masonry.clone();
                let built = self.built.clone();
                let view = cx.entity_id();
                let rows = gpui_kit::list(state.clone(), move |index, _, _| {
                    if index != 0 {
                        return div().into_any_element();
                    }
                    let masonry = masonry.clone();
                    let built = built.clone();
                    let build: Rc<Builder> = Rc::new(move |row, width, _window, _cx| {
                        built.borrow_mut().push(row);
                        div()
                            .w(px(width))
                            .h(px(if row % 2 == 0 { 120. } else { 80. }))
                            .into_any_element()
                    });
                    let grid = masonry.element(view, 800., 1., build);
                    div().w_full().child(grid).into_any_element()
                })
                .size_full();
                div()
                    .id("masonry-test")
                    .w(px(800.))
                    .h(px(500.))
                    .child(ui::scrolling_list("masonry-test-list", &state, rows))
            }
        }

        let masonry = Masonry::default();
        masonry.sync_keys((0..60).map(|index| RowKey::Folded(index, index.to_string())).collect());
        let built = Rc::new(RefCell::new(Vec::new()));
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        app.update(gpui_kit::init);
        let mut entity = None;
        let (_, cx) = app.add_window_view(|window, cx| {
            let view = cx.new(|_| View { masonry: masonry.clone(), built: built.clone() });
            entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let entity = entity.unwrap();
        cx.run_until_parked();
        cx.update(|_, _| {
            let built = built.borrow();
            assert!(built.contains(&0), "first card should be built");
            assert!(built.iter().all(|&index| index < 60));
            assert!(
                built.iter().all(|&index| index < 30),
                "offscreen cards must not be built: {built:?}"
            );
        });
        built.borrow_mut().clear();
        cx.update(|_, cx| {
            entity.update(cx, |view, cx| {
                view.masonry
                    .state
                    .scroll_to(ListOffset { item_ix: 0, offset_in_item: px(700.) });
                view.masonry
                    .sync_keys((0..60).map(|index| RowKey::Folded(index, index.to_string())).collect());
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.update(|_, _| {
            let built = built.borrow();
            assert!(
                built.iter().any(|&index| index >= 10),
                "scrolling must build later cards: {built:?}"
            );
            assert!(built.iter().all(|&index| index < 60));
        });
    }
}
