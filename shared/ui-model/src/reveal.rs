use std::{collections::HashSet, time::Duration};

use media_core::time::Instant;

use crate::motion::{
    COVER_REVEAL_COLUMN_DELAY_MS, COVER_REVEAL_ENTRANCE_MS, COVER_REVEAL_MAX_WAIT_MS,
    COVER_REVEAL_ROW_DELAY_MS,
};

pub const MAX_WAIT: Duration = Duration::from_millis(COVER_REVEAL_MAX_WAIT_MS);
pub const ROW_DELAY: Duration = Duration::from_millis(COVER_REVEAL_ROW_DELAY_MS);
pub const COLUMN_DELAY: Duration = Duration::from_millis(COVER_REVEAL_COLUMN_DELAY_MS);
pub const ENTRANCE: Duration = Duration::from_millis(COVER_REVEAL_ENTRANCE_MS);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotPhase {
    Loading(Instant),
    Buffered(Instant),
    Late,
    Shown,
}

#[derive(Clone, Debug)]
struct Slot {
    generation: u64,
    identity: String,
    phase: SlotPhase,
}

#[derive(Clone, Debug)]
struct Row {
    loading: bool,
    late_section: bool,
    visible_cols: usize,
    slots: Vec<Slot>,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            loading: false,
            late_section: false,
            visible_cols: 3,
            slots: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealAction {
    Wave { row: usize, col: usize, delay: Duration },
    QuickFade { row: usize, col: usize, text_ready: bool },
    ShowText { row: usize, col: usize },
    ShowImmediate { row: usize, col: usize },
}

#[derive(Default)]
pub struct RevealScheduler {
    rows: Vec<Row>,
    shown: HashSet<String>,
    scrolled: bool,
    next_row: Option<Instant>,
    generation: u64,
    default_visible_cols: usize,
    visible_rows: Option<usize>,
}

impl RevealScheduler {
    pub fn new(row_count: usize) -> Self {
        Self {
            rows: vec![Row::default(); row_count],
            default_visible_cols: 3,
            ..Self::default()
        }
    }

    pub fn set_grid_layout(&mut self, columns: usize, visible_rows: usize) {
        self.default_visible_cols = columns.max(1);
        self.visible_rows = Some(visible_rows.max(1));
        for row in &mut self.rows {
            row.visible_cols = self.default_visible_cols;
        }
    }

    fn ensure_row(&mut self, row: usize) -> &mut Row {
        if self.rows.len() <= row {
            let cols = self.default_visible_cols.max(1);
            self.rows
                .resize_with(row + 1, || Row { visible_cols: cols, ..Row::default() });
        }
        &mut self.rows[row]
    }

    pub fn reset(&mut self) {
        let count = self.rows.len();
        self.rows.clear();
        self.rows.resize_with(count, Row::default);
        self.shown.clear();
        self.scrolled = false;
        self.next_row = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn is_scrolled(&self) -> bool {
        self.scrolled
    }

    pub fn reset_viewport(&mut self) {
        self.scrolled = false;
        self.next_row = None;
        for row in &mut self.rows {
            row.late_section = false;
        }
    }

    pub fn set_row_loading(&mut self, row: usize, loading: bool) {
        let entry = self.ensure_row(row);
        entry.loading = loading;
        if loading {
            entry.slots.clear();
            entry.late_section = false;
        }
    }

    pub fn set_row_empty(&mut self, row: usize) {
        let entry = self.ensure_row(row);
        entry.loading = false;
        entry.late_section = false;
        entry.slots.clear();
    }

    pub fn begin_row(&mut self, row: usize, count: usize, visible_cols: usize) {
        let entry = self.ensure_row(row);
        entry.loading = false;
        entry.late_section = false;
        entry.visible_cols = visible_cols.max(1);
        entry.slots.clear();
        entry.slots.reserve(count);
    }

    pub fn register_slot(
        &mut self,
        row: usize,
        col: usize,
        identity: String,
        has_cover: bool,
        animate: bool,
        now: Instant,
    ) -> (u64, bool) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let immediate = !animate || !has_cover || self.shown.contains(&identity);
        let phase = if immediate {
            self.shown.insert(identity.clone());
            SlotPhase::Shown
        } else {
            SlotPhase::Loading(now)
        };
        let entry = self.ensure_row(row);
        if entry.slots.len() <= col {
            entry.slots.resize_with(col + 1, || Slot {
                generation: 0,
                identity: String::new(),
                phase: SlotPhase::Shown,
            });
        }
        entry.slots[col] = Slot { generation, identity, phase };
        (generation, immediate)
    }

    pub fn mark_loaded(
        &mut self,
        row: usize,
        col: usize,
        generation: u64,
        animate: bool,
        now: Instant,
    ) -> (Vec<RevealAction>, Option<Instant>) {
        let Some(slot) = self.rows.get_mut(row).and_then(|r| r.slots.get_mut(col)) else {
            return (Vec::new(), None);
        };
        if slot.generation != generation {
            return (Vec::new(), None);
        }
        if !animate {
            slot.phase = SlotPhase::Shown;
            self.shown.insert(slot.identity.clone());
            return (vec![RevealAction::ShowImmediate { row, col }], None);
        }
        match slot.phase {
            SlotPhase::Shown | SlotPhase::Buffered(_) => return (Vec::new(), None),
            SlotPhase::Late => {
                slot.phase = SlotPhase::Shown;
                self.shown.insert(slot.identity.clone());
                return (
                    vec![RevealAction::QuickFade { row, col, text_ready: true }],
                    self.next_wake(now),
                );
            }
            SlotPhase::Loading(_) => {
                if self.scrolled {
                    slot.phase = SlotPhase::Shown;
                    self.shown.insert(slot.identity.clone());
                    return (
                        vec![RevealAction::QuickFade { row, col, text_ready: false }],
                        self.next_wake(now),
                    );
                }
                slot.phase = SlotPhase::Buffered(now);
            }
        }
        self.flush(now, animate)
    }

    pub fn mark_failed(
        &mut self,
        row: usize,
        col: usize,
        generation: u64,
        animate: bool,
        now: Instant,
    ) -> (Vec<RevealAction>, Option<Instant>) {
        let Some(slot) = self.rows.get_mut(row).and_then(|r| r.slots.get_mut(col)) else {
            return (Vec::new(), None);
        };
        if slot.generation != generation || slot.phase == SlotPhase::Shown {
            return (Vec::new(), None);
        }
        slot.phase = SlotPhase::Shown;
        self.shown.insert(slot.identity.clone());
        let mut actions = vec![RevealAction::ShowImmediate { row, col }];
        let (more, wake) = self.flush(now, animate);
        actions.extend(more);
        (actions, wake)
    }

    pub fn on_scroll(&mut self, now: Instant, animate: bool) -> (Vec<RevealAction>, Option<Instant>) {
        if self.scrolled {
            return (Vec::new(), self.next_wake(now));
        }
        self.scrolled = true;
        self.flush(now, animate)
    }

    fn earliest_buffered_after(&self, row: usize) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        for candidate in self.rows.iter().skip(row + 1) {
            let visible = candidate.visible_cols.min(candidate.slots.len());
            for slot in &candidate.slots[..visible] {
                if let SlotPhase::Buffered(since) = slot.phase {
                    earliest = Some(earliest.map_or(since, |at| at.min(since)));
                }
            }
        }
        earliest
    }

    fn next_wake(&self, now: Instant) -> Option<Instant> {
        let mut wake: Option<Instant> = None;
        for row in &self.rows {
            for slot in &row.slots {
                if let SlotPhase::Loading(since) = slot.phase {
                    let at = since + MAX_WAIT + ENTRANCE;
                    if at > now {
                        wake = Some(wake.map_or(at, |next| next.min(at)));
                    }
                }
            }
        }
        wake
    }

    pub fn flush(&mut self, now: Instant, animate: bool) -> (Vec<RevealAction>, Option<Instant>) {
        let mut actions = Vec::new();
        if !animate {
            for (r, row) in self.rows.iter_mut().enumerate() {
                for (c, slot) in row.slots.iter_mut().enumerate() {
                    if slot.phase != SlotPhase::Shown {
                        slot.phase = SlotPhase::Shown;
                        self.shown.insert(slot.identity.clone());
                        actions.push(RevealAction::ShowImmediate { row: r, col: c });
                    }
                }
            }
            return (actions, None);
        }

        if self.scrolled {
            let mut wake: Option<Instant> = None;
            for (r, row) in self.rows.iter_mut().enumerate() {
                for (c, slot) in row.slots.iter_mut().enumerate() {
                    match slot.phase {
                        SlotPhase::Buffered(_) => {
                            slot.phase = SlotPhase::Shown;
                            self.shown.insert(slot.identity.clone());
                            actions.push(RevealAction::QuickFade { row: r, col: c, text_ready: false });
                        }
                        SlotPhase::Loading(since) => {
                            let at = since + MAX_WAIT + ENTRANCE;
                            if now >= at {
                                slot.phase = SlotPhase::Late;
                                actions.push(RevealAction::ShowText { row: r, col: c });
                            } else {
                                wake = Some(wake.map_or(at, |next| next.min(at)));
                            }
                        }
                        SlotPhase::Late | SlotPhase::Shown => {}
                    }
                }
            }
            return (actions, wake);
        }

        let mut wake: Option<Instant> = None;
        let mut next_row = self.next_row;
        let row_count = self.rows.len();
        let visible_rows = self.visible_rows.unwrap_or(row_count).min(row_count);

        for r in 0..visible_rows {
            if self.rows[r].loading {
                if self.rows[r].late_section {
                    continue;
                }
                if let Some(lower_since) = self.earliest_buffered_after(r) {
                    let deadline = lower_since + MAX_WAIT;
                    if now < deadline {
                        wake = Some(wake.map_or(deadline, |next| next.min(deadline)));
                        break;
                    }
                    self.rows[r].late_section = true;
                }
                continue;
            }

            let visible_end = self.rows[r].visible_cols.min(self.rows[r].slots.len());
            let mut has_loading = false;
            let mut row_buffered: Option<Instant> = None;
            for slot in &self.rows[r].slots[..visible_end] {
                match slot.phase {
                    SlotPhase::Loading(_) => has_loading = true,
                    SlotPhase::Buffered(since) => {
                        row_buffered = Some(row_buffered.map_or(since, |at| at.min(since)));
                    }
                    SlotPhase::Late | SlotPhase::Shown => {}
                }
            }

            if has_loading {
                if let Some(since) = row_buffered {
                    let deadline = since + MAX_WAIT;
                    if now < deadline {
                        wake = Some(wake.map_or(deadline, |next| next.min(deadline)));
                        break;
                    }
                } else if let Some(lower_since) = self.earliest_buffered_after(r) {
                    let deadline = lower_since + MAX_WAIT;
                    if now < deadline {
                        wake = Some(wake.map_or(deadline, |next| next.min(deadline)));
                        break;
                    }
                    for (c, slot) in self.rows[r].slots[..visible_end].iter_mut().enumerate() {
                        if matches!(slot.phase, SlotPhase::Loading(_)) {
                            slot.phase = SlotPhase::Late;
                            actions.push(RevealAction::ShowText { row: r, col: c });
                        }
                    }
                    continue;
                } else {
                    continue;
                }
            }

            if row_buffered.is_some() {
                let start = next_row.unwrap_or(now).max(now);
                let mut released = false;
                for c in 0..visible_end {
                    let slot = &mut self.rows[r].slots[c];
                    match slot.phase {
                        SlotPhase::Loading(_) => {
                            slot.phase = SlotPhase::Late;
                            actions.push(RevealAction::ShowText { row: r, col: c });
                        }
                        SlotPhase::Buffered(_) => {
                            slot.phase = SlotPhase::Shown;
                            self.shown.insert(slot.identity.clone());
                            let delay = (start + COLUMN_DELAY * c as u32).saturating_duration_since(now);
                            actions.push(RevealAction::Wave { row: r, col: c, delay });
                            released = true;
                        }
                        SlotPhase::Late | SlotPhase::Shown => {}
                    }
                }
                if released {
                    next_row = Some(start + ROW_DELAY);
                }
            }
        }

        self.next_row = next_row;

        for (r, row) in self.rows.iter_mut().enumerate() {
            for (c, slot) in row.slots.iter_mut().enumerate() {
                if (r >= visible_rows || c >= row.visible_cols)
                    && matches!(slot.phase, SlotPhase::Buffered(_))
                {
                    slot.phase = SlotPhase::Shown;
                    self.shown.insert(slot.identity.clone());
                    actions.push(RevealAction::QuickFade { row: r, col: c, text_ready: false });
                } else if let SlotPhase::Loading(since) = slot.phase {
                    let at = since + MAX_WAIT + ENTRANCE;
                    if now >= at {
                        slot.phase = SlotPhase::Late;
                        actions.push(RevealAction::ShowText { row: r, col: c });
                    } else {
                        wake = Some(wake.map_or(at, |next| next.min(at)));
                    }
                }
            }
        }

        (actions, wake)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { cases: 96, failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn loaded_covers_are_released_once_even_when_neighbors_never_finish(
            visible in 1usize..=6,
            order in prop::collection::vec(0usize..8, 1..=16),
        ) {
            let now = Instant::now();
            let (mut engine, generations) = setup_grid(1, 8, now);
            engine.set_grid_layout(visible, 1);
            let mut released = Vec::new();
            let mut wake = None;
            let mut loaded = HashSet::new();
            for col in order {
                if !loaded.insert(col) {
                    continue;
                }
                let (actions, next) = engine.mark_loaded(0, col, generations[0][col], true, now);
                released.extend(actions);
                wake = next;
            }
            let mut previous = now;
            while let Some(at) = wake {
                prop_assert!(at > previous && at <= now + MAX_WAIT + ENTRANCE);
                previous = at;
                let (actions, next) = engine.flush(at, true);
                released.extend(actions);
                wake = next;
            }
            for action in released {
                match action {
                    RevealAction::Wave { col, .. } | RevealAction::QuickFade { col, .. } => {
                        prop_assert!(loaded.remove(&col));
                    }
                    RevealAction::ShowText { col, .. } => prop_assert!(!loaded.contains(&col)),
                    RevealAction::ShowImmediate { .. } => prop_assert!(false),
                }
            }
            prop_assert!(loaded.is_empty(), "unreleased covers: {:?}", loaded);
            prop_assert!(wake.is_none());
        }
    }

    fn setup_grid(rows: usize, cols: usize, now: Instant) -> (RevealScheduler, Vec<Vec<u64>>) {
        let mut engine = RevealScheduler::new(rows);
        let mut gens = Vec::new();
        for r in 0..rows {
            engine.begin_row(r, cols, cols);
            let mut row_gens = Vec::new();
            for c in 0..cols {
                let (slot_gen, immediate) =
                    engine.register_slot(r, c, format!("r{r}c{c}"), true, true, now);
                assert!(!immediate);
                row_gens.push(slot_gen);
            }
            gens.push(row_gens);
        }
        (engine, gens)
    }

    #[test]
    fn out_of_order_decoding_across_rows_releases_top_left_to_bottom_right() {
        let start = Instant::now();
        let (mut engine, gens) = setup_grid(3, 3, start);

        let (actions, wake) = engine.mark_loaded(2, 2, gens[2][2], true, start);
        assert!(actions.is_empty());
        assert_eq!(wake, Some(start + MAX_WAIT));

        for (r, row) in gens.iter().enumerate() {
            for (c, &generation) in row.iter().enumerate() {
                if (r, c) == (0, 0) || (r, c) == (2, 2) {
                    continue;
                }
                let (actions, _) =
                    engine.mark_loaded(r, c, generation, true, start + Duration::from_millis(5));
                assert!(actions.is_empty());
            }
        }

        let ready = start + Duration::from_millis(10);
        let (actions, _) = engine.mark_loaded(0, 0, gens[0][0], true, ready);
        assert_eq!(actions.len(), 9);
        for r in 0..3 {
            for c in 0..3 {
                let expected = ROW_DELAY * r as u32 + COLUMN_DELAY * c as u32;
                assert!(
                    actions.contains(&RevealAction::Wave { row: r, col: c, delay: expected }),
                    "missing wave for ({r}, {c}) with delay {expected:?}, got {actions:?}"
                );
            }
        }
    }

    #[test]
    fn slow_cover_releases_at_max_wait_and_fades_in_later_without_blocking() {
        let start = Instant::now();
        let (mut engine, gens) = setup_grid(2, 2, start);

        let (actions, wake) = engine.mark_loaded(0, 1, gens[0][1], true, start);
        assert!(actions.is_empty());
        assert_eq!(wake, Some(start + MAX_WAIT));
        let (actions, _) = engine.mark_loaded(1, 0, gens[1][0], true, start);
        assert!(actions.is_empty());
        let (actions, _) = engine.mark_loaded(1, 1, gens[1][1], true, start);
        assert!(actions.is_empty());

        let (actions, _) = engine.flush(start + MAX_WAIT, true);
        assert!(actions.contains(&RevealAction::ShowText { row: 0, col: 0 }));
        assert!(actions.contains(&RevealAction::Wave { row: 0, col: 1, delay: COLUMN_DELAY }));
        assert!(actions.contains(&RevealAction::Wave { row: 1, col: 0, delay: ROW_DELAY }));
        assert!(actions.contains(&RevealAction::Wave {
            row: 1,
            col: 1,
            delay: ROW_DELAY + COLUMN_DELAY,
        }));

        let (actions, _) =
            engine.mark_loaded(0, 0, gens[0][0], true, start + Duration::from_millis(200));
        assert_eq!(actions, vec![RevealAction::QuickFade { row: 0, col: 0, text_ready: true }]);
    }

    #[test]
    fn loading_upper_section_holds_lower_section_up_to_max_wait_only() {
        let start = Instant::now();
        let mut engine = RevealScheduler::new(2);
        engine.set_row_loading(0, true);
        engine.begin_row(1, 2, 2);
        let (g0, _) = engine.register_slot(1, 0, "b0".into(), true, true, start);
        let (g1, _) = engine.register_slot(1, 1, "b1".into(), true, true, start);

        let (actions, wake) = engine.mark_loaded(1, 0, g0, true, start);
        assert!(actions.is_empty());
        assert_eq!(wake, Some(start + MAX_WAIT));
        let (actions, _) = engine.mark_loaded(1, 1, g1, true, start);
        assert!(actions.is_empty());

        let (actions, _) = engine.flush(start + MAX_WAIT, true);
        assert_eq!(
            actions,
            vec![
                RevealAction::Wave { row: 1, col: 0, delay: Duration::ZERO },
                RevealAction::Wave { row: 1, col: 1, delay: COLUMN_DELAY },
            ]
        );
    }

    #[test]
    fn scrolling_cancels_pending_waits_and_switches_to_quick_fade() {
        let start = Instant::now();
        let (mut engine, gens) = setup_grid(1, 2, start);
        let (actions, _) = engine.mark_loaded(0, 1, gens[0][1], true, start);
        assert!(actions.is_empty());

        let (actions, _) = engine.on_scroll(start + Duration::from_millis(5), true);
        assert_eq!(actions, vec![RevealAction::QuickFade { row: 0, col: 1, text_ready: false }]);

        let (actions, _) = engine.mark_loaded(0, 0, gens[0][0], true, start + Duration::from_millis(10));
        assert_eq!(actions, vec![RevealAction::QuickFade { row: 0, col: 0, text_ready: false }]);
    }

    #[test]
    fn old_callbacks_cannot_reveal_a_replacement_or_discard_its_pending_wave() {
        let now = Instant::now();
        let (mut engine, generations) = setup_grid(1, 2, now);
        let old = generations[0][0];
        let (current, _) = engine.register_slot(0, 0, "replacement".into(), true, true, now);
        let (_, wake) = engine.mark_loaded(0, 0, current, true, now);
        assert_eq!(engine.mark_failed(0, 0, old, true, now), (vec![], None));
        assert_eq!(engine.mark_loaded(0, 0, old, false, now), (vec![], None));
        let (actions, _) = engine.flush(wake.unwrap(), true);
        assert_eq!(
            actions,
            [
                RevealAction::Wave { row: 0, col: 0, delay: Duration::ZERO },
                RevealAction::ShowText { row: 0, col: 1 },
            ]
        );
    }

    #[test]
    fn retained_identities_stay_visible_and_reduced_motion_never_waits() {
        let start = Instant::now();
        let (mut engine, gens) = setup_grid(1, 2, start);
        engine.mark_loaded(0, 0, gens[0][0], true, start);
        let (actions, _) = engine.mark_loaded(0, 1, gens[0][1], true, start);
        assert_eq!(actions.len(), 2);

        engine.begin_row(0, 2, 2);
        let (_, immediate0) = engine.register_slot(0, 0, "r0c0".into(), true, true, start);
        let (_, immediate1) = engine.register_slot(0, 1, "new".into(), true, true, start);
        assert!(immediate0);
        assert!(!immediate1);

        let (_, reduced) = engine.register_slot(0, 1, "other".into(), true, false, start);
        assert!(reduced);
    }

    #[test]
    fn overscan_grid_rows_do_not_block_visible_rows_and_use_quick_fade() {
        let start = Instant::now();
        let mut engine = RevealScheduler::new(4);
        engine.set_grid_layout(2, 2);
        let (g00, _) = engine.register_slot(0, 0, "00".into(), true, true, start);
        let (g01, _) = engine.register_slot(0, 1, "01".into(), true, true, start);
        let (g20, _) = engine.register_slot(2, 0, "20".into(), true, true, start);

        // Overscan row 2 finishes first while visible row 0 is still loading.
        let (actions, _) = engine.mark_loaded(2, 0, g20, true, start);
        assert_eq!(actions, vec![RevealAction::QuickFade { row: 2, col: 0, text_ready: false }]);

        // Visible row 0 still releases on its diagonal wave when ready.
        let (actions, _) = engine.mark_loaded(0, 1, g01, true, start);
        assert!(actions.is_empty());
        let (actions, _) = engine.mark_loaded(0, 0, g00, true, start);
        assert_eq!(
            actions,
            vec![
                RevealAction::Wave { row: 0, col: 0, delay: Duration::ZERO },
                RevealAction::Wave { row: 0, col: 1, delay: COLUMN_DELAY },
            ]
        );
    }
}
