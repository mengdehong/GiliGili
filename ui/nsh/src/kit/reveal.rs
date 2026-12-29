use std::time::Instant;

use crate::Task;
use nsh_core::prelude::*;
use ui_model::{
    motion::{
        COVER_REVEAL_ENTRANCE_MS, COVER_REVEAL_INITIAL_SCALE, COVER_REVEAL_INITIAL_TEXT,
        COVER_REVEAL_QUICK_FADE_MS,
    },
    reveal::{RevealAction, RevealScheduler},
};

const QUICK_FADE_MS: f32 = COVER_REVEAL_QUICK_FADE_MS as f32;
const ENTRANCE_MS: f32 = COVER_REVEAL_ENTRANCE_MS as f32;
const INITIAL_SCALE: f32 = COVER_REVEAL_INITIAL_SCALE;
const INITIAL_TEXT: f32 = COVER_REVEAL_INITIAL_TEXT;
const EASE_OUT_CUBIC: Easing = Easing::Bezier(1.0 / 3.0, 1.0, 2.0 / 3.0, 1.0);

#[derive(Clone, Copy)]
struct SlotTargets {
    cover: Motion,
    text: AnimatedValue,
}

struct RevealState {
    scheduler: RevealScheduler,
    targets: Vec<Vec<Option<SlotTargets>>>,
}

impl RevealState {
    fn new(row_count: usize) -> Self {
        Self {
            scheduler: RevealScheduler::new(row_count),
            targets: vec![Vec::new(); row_count],
        }
    }

    fn ensure_row(&mut self, row: usize) -> &mut Vec<Option<SlotTargets>> {
        if self.targets.len() <= row {
            self.targets.resize_with(row + 1, Vec::new);
        }
        &mut self.targets[row]
    }
}

#[derive(Clone, Copy)]
struct SlotBinding {
    row: usize,
    col: usize,
    generation: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct RevealSlot {
    pub(crate) cover: Motion,
    pub(crate) text: AnimatedValue,
    reveal: CoverReveal,
    binding: Stored<Option<SlotBinding>>,
}

impl RevealSlot {
    pub(crate) fn on_load(self) {
        if let Some(binding) = self.binding.get() {
            self.reveal
                .mark_loaded(binding.row, binding.col, binding.generation);
        }
    }

    pub(crate) fn on_error(self) {
        if let Some(binding) = self.binding.get() {
            self.reveal
                .mark_failed(binding.row, binding.col, binding.generation);
        }
    }

    pub(crate) fn rebind(self, row: usize, col: usize, identity: String, has_cover: bool) {
        self.reveal.bind_existing(
            self.binding,
            self.cover,
            self.text,
            row,
            col,
            identity,
            has_cover,
        );
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CoverReveal {
    state: Stored<RevealState>,
    wake_at: Stored<Option<Instant>>,
    wake: Task,
}

impl CoverReveal {
    pub(crate) fn new(row_count: usize) -> Self {
        Self {
            state: stored(RevealState::new(row_count)),
            wake_at: stored(None),
            wake: Task::new(),
        }
    }

    pub(crate) fn reset(self) {
        self.wake.cancel();
        self.wake_at.replace(None);
        self.state.with(|state| {
            state.scheduler.reset();
            for row in &mut state.targets {
                row.clear();
            }
        });
    }

    pub(crate) fn set_grid_layout(self, columns: usize, visible_rows: usize) {
        self.state
            .with(|state| state.scheduler.set_grid_layout(columns, visible_rows));
    }

    pub(crate) fn reset_viewport(self) {
        self.state.with(|state| state.scheduler.reset_viewport());
    }

    pub(crate) fn set_row_loading(self, row: usize, loading: bool) {
        self.state.with(|state| {
            state.scheduler.set_row_loading(row, loading);
            if loading {
                state.ensure_row(row).clear();
            }
        });
    }

    pub(crate) fn set_row_empty(self, row: usize) {
        self.state.with(|state| {
            state.scheduler.set_row_empty(row);
            state.ensure_row(row).clear();
        });
        self.flush();
    }

    pub(crate) fn begin_row(self, row: usize, count: usize, visible_cols: usize) {
        self.state.with(|state| {
            state.scheduler.begin_row(row, count, visible_cols);
            let row_targets = state.ensure_row(row);
            row_targets.clear();
            row_targets.resize(count, None);
        });
    }

    pub(crate) fn dynamic_slot(self) -> RevealSlot {
        RevealSlot {
            cover: motion(),
            text: animated_value(1.0),
            reveal: self,
            binding: stored(None),
        }
    }

    pub(crate) fn slot(
        self,
        row: usize,
        col: usize,
        identity: String,
        has_cover: bool,
    ) -> RevealSlot {
        let slot = self.dynamic_slot();
        slot.rebind(row, col, identity, has_cover);
        slot
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_existing(
        self,
        binding: Stored<Option<SlotBinding>>,
        cover: Motion,
        text: AnimatedValue,
        row: usize,
        col: usize,
        identity: String,
        has_cover: bool,
    ) {
        let animate = !untracked(reduce_motion);
        let (generation, immediate, scrolled) = self.state.with(|state| {
            let scrolled = state.scheduler.is_scrolled();
            let (generation, immediate) = state.scheduler.register_slot(
                row,
                col,
                identity,
                has_cover,
                animate,
                Instant::now(),
            );
            let row_targets = state.ensure_row(row);
            if row_targets.len() <= col {
                row_targets.resize(col + 1, None);
            }
            row_targets[col] = Some(SlotTargets { cover, text });
            (generation, immediate, scrolled)
        });
        binding.replace(Some(SlotBinding {
            row,
            col,
            generation,
        }));
        if immediate {
            cover.reset();
            text.set(1.0);
        } else {
            cover.value(MotionChannel::Opacity).set(0.0);
            cover
                .value(MotionChannel::Scale)
                .set(if scrolled { 1.0 } else { INITIAL_SCALE });
            text.set(INITIAL_TEXT);
        }
    }

    pub(crate) fn on_scroll(self) {
        let animate = !untracked(reduce_motion);
        let (actions, wake) = self
            .state
            .with(|state| state.scheduler.on_scroll(Instant::now(), animate));
        self.apply(actions, wake);
    }

    pub(crate) fn flush(self) {
        let animate = !untracked(reduce_motion);
        let (actions, wake) = self
            .state
            .with(|state| state.scheduler.flush(Instant::now(), animate));
        self.apply(actions, wake);
    }

    fn mark_loaded(self, row: usize, col: usize, generation: u64) {
        let animate = !untracked(reduce_motion);
        let (actions, wake) = self.state.with(|state| {
            state
                .scheduler
                .mark_loaded(row, col, generation, animate, Instant::now())
        });
        self.apply(actions, wake);
    }

    fn mark_failed(self, row: usize, col: usize, generation: u64) {
        let animate = !untracked(reduce_motion);
        let (actions, wake) = self.state.with(|state| {
            state
                .scheduler
                .mark_failed(row, col, generation, animate, Instant::now())
        });
        self.apply(actions, wake);
    }

    fn apply(self, actions: Vec<RevealAction>, wake: Option<Instant>) {
        if actions.is_empty() && wake.is_none() {
            return;
        }
        if !actions.is_empty() {
            let targets: Vec<_> = self.state.with(|state| {
                actions
                    .into_iter()
                    .filter_map(|action| {
                        let (row, col) = match action {
                            RevealAction::Wave { row, col, .. }
                            | RevealAction::QuickFade { row, col, .. }
                            | RevealAction::ShowText { row, col }
                            | RevealAction::ShowImmediate { row, col } => (row, col),
                        };
                        let target = state.targets.get(row)?.get(col).copied().flatten()?;
                        Some((action, target))
                    })
                    .collect()
            });
            for (action, target) in targets {
                match action {
                    RevealAction::Wave { delay, .. } => {
                        let delay_ms = delay.as_secs_f32() * 1000.0;
                        let spec = MotionSpec::new(
                            KeyframeTiming::new(ENTRANCE_MS)
                                .delay(delay_ms)
                                .easing(EASE_OUT_CUBIC),
                        )
                        .values(MotionChannel::Opacity, [0.0, 1.0])
                        .values(MotionChannel::Scale, [INITIAL_SCALE, 1.0]);
                        let _ = target.cover.play(spec);
                        let timing = Timing::new(ENTRANCE_MS, EASE_OUT_CUBIC);
                        if delay_ms > 0.0 {
                            let _ = Animation::sequence([
                                Animation::delay(delay_ms),
                                Animation::timing(&target.text, 1.0, timing),
                            ])
                            .start();
                        } else {
                            let _ = Animation::timing(&target.text, 1.0, timing).start();
                        }
                    }
                    RevealAction::QuickFade { text_ready, .. } => {
                        target.cover.value(MotionChannel::Scale).set(1.0);
                        let spec = MotionSpec::new(
                            KeyframeTiming::new(QUICK_FADE_MS).easing(EASE_OUT_CUBIC),
                        )
                        .values(MotionChannel::Opacity, [0.0, 1.0]);
                        let _ = target.cover.play(spec);
                        if !text_ready {
                            let _ = Animation::timing(
                                &target.text,
                                1.0,
                                Timing::new(QUICK_FADE_MS, EASE_OUT_CUBIC),
                            )
                            .start();
                        }
                    }
                    RevealAction::ShowText { .. } => {
                        let _ = Animation::timing(
                            &target.text,
                            1.0,
                            Timing::new(QUICK_FADE_MS, EASE_OUT_CUBIC),
                        )
                        .start();
                    }
                    RevealAction::ShowImmediate { .. } => {
                        target.cover.reset();
                        target.text.set(1.0);
                    }
                }
            }
        }

        let Some(at) = wake else {
            self.wake.cancel();
            self.wake_at.replace(None);
            return;
        };
        let now = Instant::now();
        if self
            .wake_at
            .get()
            .is_some_and(|existing| existing > now && existing <= at)
        {
            return;
        }
        self.wake_at.replace(Some(at));
        self.wake.start(async move {
            timer(at.saturating_duration_since(Instant::now())).await;
            self.wake_at.replace(None);
            self.flush();
        });
    }
}
