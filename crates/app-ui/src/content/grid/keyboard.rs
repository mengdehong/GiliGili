use std::{cell::Cell, rc::Rc};

use gpui_kit::{App, Bounds, FocusHandle, Pixels, ScrollHandle, Window, point, px};

use crate::shortcuts::GridCommand;

use super::GridRow;

#[derive(Clone)]
pub(super) struct KeyboardRows {
    pub(super) first: usize,
    pub(super) count: usize,
    pub(super) columns: usize,
    pub(super) rows: Rc<[GridRow]>,
    pub(super) bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) scroll: ScrollHandle,
}

impl KeyboardRows {
    fn bounds(&self, row: usize) -> Option<(Pixels, Pixels)> {
        let top = self.bounds.get()?.top() + self.scroll.offset().y + self.rows[row].offset;
        Some((top, top + self.rows[row].height))
    }

    fn items(&self, row: usize) -> usize {
        (self.count - row * self.columns).min(self.columns)
    }
}

pub(crate) struct GridSelection<K> {
    active: Option<K>,
    keys: Vec<K>,
    segments: Vec<KeyboardRows>,
    card_focus: Vec<(K, FocusHandle)>,
}

impl<K> Default for GridSelection<K> {
    fn default() -> Self {
        Self {
            active: None,
            keys: Vec::new(),
            segments: Vec::new(),
            card_focus: Vec::new(),
        }
    }
}

impl<K: Clone + Eq> GridSelection<K> {
    pub(crate) fn layout(&mut self, keys: impl IntoIterator<Item = K>) {
        self.keys.clear();
        self.keys.extend(keys);
        self.active = self.active.take().filter(|key| self.keys.contains(key));
        self.card_focus.retain(|(key, _)| self.keys.contains(key));
        self.segments.clear();
    }

    pub(crate) fn active(&self) -> Option<&K> {
        self.active.as_ref()
    }

    pub(crate) fn has_items(&self) -> bool {
        !self.keys.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.active = None;
    }

    pub(crate) fn select(&mut self, key: &K) {
        if self.keys.contains(key) {
            self.active = Some(key.clone());
        }
    }

    pub(crate) fn sync_focus(&mut self, window: &Window) {
        if let Some((key, _)) = self
            .card_focus
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
        {
            self.active = Some(key.clone());
        }
    }

    pub(crate) fn card_focus(&mut self, key: &K, cx: &App) -> FocusHandle {
        if let Some((_, focus)) = self.card_focus.iter().find(|(card, _)| card == key) {
            return focus.clone();
        }
        let focus = cx.focus_handle().tab_stop(true);
        self.card_focus.push((key.clone(), focus.clone()));
        focus
    }

    pub(crate) fn navigate(&mut self, command: GridCommand) -> Option<K> {
        let active = self
            .active
            .as_ref()
            .and_then(|active| self.keys.iter().position(|key| key == active));
        let position = match command {
            GridCommand::Left | GridCommand::Down | GridCommand::Up | GridCommand::Right => {
                match active {
                    Some(index) => self.adjacent(index, command).unwrap_or(index),
                    None => self.first_visible(),
                }
            }
            _ => active.unwrap_or_else(|| self.first_visible()),
        };
        let key = self.keys.get(position)?.clone();
        self.active = Some(key.clone());
        self.reveal(position);
        Some(key)
    }

    fn first_visible(&self) -> usize {
        self.segments
            .iter()
            .find_map(|segment| {
                let top = segment.scroll.bounds().top();
                (0..segment.rows.len())
                    .find(|&row| segment.bounds(row).is_some_and(|(_, bottom)| bottom > top))
                    .map(|row| segment.first + row * segment.columns)
            })
            .unwrap_or(0)
    }

    fn position(&self, index: usize) -> Option<(usize, usize, usize)> {
        let segment = self
            .segments
            .iter()
            .position(|segment| (segment.first..segment.first + segment.count).contains(&index))?;
        let layout = &self.segments[segment];
        let index = index - layout.first;
        Some((segment, index / layout.columns, index % layout.columns))
    }

    fn adjacent(&self, index: usize, command: GridCommand) -> Option<usize> {
        let (segment, row, column) = self.position(index)?;
        let current = &self.segments[segment];
        let (target, row, column) = match command {
            GridCommand::Left if column > 0 => (current, row, column - 1),
            GridCommand::Right if column + 1 < current.items(row) => (current, row, column + 1),
            GridCommand::Up if row > 0 => (current, row - 1, column),
            GridCommand::Up => {
                let previous = self.segments.get(segment.checked_sub(1)?)?;
                (previous, previous.rows.len() - 1, column)
            }
            GridCommand::Down if row + 1 < current.rows.len() => (current, row + 1, column),
            GridCommand::Down => (self.segments.get(segment + 1)?, 0, column),
            _ => return None,
        };
        Some(target.first + row * target.columns + column.min(target.items(row) - 1))
    }

    fn reveal(&self, index: usize) {
        let Some((segment, row, _)) = self.position(index) else {
            return;
        };
        let layout = &self.segments[segment];
        let Some((top, bottom)) = layout.bounds(row) else {
            return;
        };
        let scroll = &layout.scroll;
        let viewport = scroll.bounds();
        let delta = if top < viewport.top() {
            viewport.top() - top
        } else if bottom > viewport.bottom() {
            (viewport.bottom() - bottom).max(viewport.top() - top)
        } else {
            return;
        };
        let offset = scroll.offset();
        scroll.set_offset(point(
            offset.x,
            (offset.y + delta).clamp(-scroll.max_offset().y, px(0.)),
        ));
    }

    pub(crate) fn track_measured(
        &mut self,
        columns: usize,
        scroll: &ScrollHandle,
        bounds: &[Bounds<Pixels>],
    ) {
        let Some(first) = bounds.first() else { return };
        let mut origin = first.origin;
        origin.y -= scroll.offset().y;
        self.segments.clear();
        self.track(KeyboardRows {
            first: 0,
            count: bounds.len(),
            columns,
            rows: bounds
                .chunks(columns)
                .map(|row| {
                    let top = row
                        .iter()
                        .fold(row[0].top(), |top, item| top.min(item.top()));
                    let bottom = row
                        .iter()
                        .fold(row[0].bottom(), |bottom, item| bottom.max(item.bottom()));
                    GridRow {
                        offset: top - first.top(),
                        height: bottom - top,
                    }
                })
                .collect(),
            bounds: Rc::new(Cell::new(Some(Bounds::new(origin, first.size)))),
            scroll: scroll.clone(),
        });
    }

    pub(super) fn track(&mut self, segment: KeyboardRows) {
        self.segments.push(segment);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn track(selection: &mut GridSelection<usize>, first: usize, count: usize, columns: usize) {
        let height = px(100.);
        selection.track(KeyboardRows {
            first,
            count,
            columns,
            rows: (0..count.div_ceil(columns))
                .map(|row| GridRow {
                    offset: height * row as f32,
                    height,
                })
                .collect(),
            bounds: Rc::new(Cell::new(Some(Bounds::new(
                point(px(0.), px(0.)),
                size(px(200.), px(300.)),
            )))),
            scroll: ScrollHandle::new(),
        });
    }

    #[test]
    fn vertical_navigation_crosses_retained_marker_without_wrapping_the_column() {
        let mut selection = GridSelection::default();
        selection.layout(0..11);
        track(&mut selection, 0, 5, 3);
        track(&mut selection, 5, 6, 3);
        assert_eq!(selection.navigate(GridCommand::Right), Some(0));
        assert_eq!(selection.navigate(GridCommand::Right), Some(1));
        assert_eq!(selection.navigate(GridCommand::Down), Some(4));
        assert_eq!(selection.navigate(GridCommand::Down), Some(6));
        assert_eq!(selection.navigate(GridCommand::Up), Some(4));
    }

    #[test]
    fn navigation_preserves_result_identity_across_reflow_and_removal() {
        let mut selection = GridSelection::default();
        selection.layout(0..7);
        track(&mut selection, 0, 7, 3);
        selection.navigate(GridCommand::Right);
        assert_eq!(selection.navigate(GridCommand::Down), Some(3));
        selection.layout(1..7);
        track(&mut selection, 0, 6, 2);
        assert_eq!(selection.navigate(GridCommand::Down), Some(5));
        selection.layout(1..5);
        track(&mut selection, 0, 4, 2);
        assert_eq!(selection.navigate(GridCommand::Open), Some(1));
    }
}
