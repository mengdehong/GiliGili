//! Only the current episode's official playback markers are available here.
//! The same decision engine drives GPUI. Its state belongs to the episode,
//! so a quality or decoder change cannot re-arm an already watched interval.
use app_core::segments::{Behavior, Clip as Segment, PgcKind, PgcSegment, Preferences, SegmentRun};

use super::*;

pub(super) struct Credits {
    prefs: Preferences,
    run: SegmentRun,
}

impl Credits {
    pub(super) fn new(prefs: Preferences) -> Self {
        Self {
            prefs,
            run: SegmentRun::default(),
        }
    }

    pub(super) fn reset(&mut self) {
        self.run = SegmentRun::default();
    }

    pub(super) fn seek_started(&mut self) {
        self.run.seek_started();
    }
}

impl Player {
    pub(super) fn check_credits(self) {
        let target = self.catalog.with(|session| {
            let segments = session.as_ref()?.segments();
            if segments.pgc.is_empty()
                || self.pending_seek.get().is_some()
                || self.scrub.with_untracked(Option::is_some)
                || self.error.with_untracked(Option::is_some)
                || self.downloading.get_untracked()
                || self.access.get_untracked().is_limited()
                || self.shell.in_pip.get_untracked()
                || self.selecting()
                || untracked(lifecycle) == Lifecycle::Background
            {
                return None;
            }
            self.status.with_untracked(|s| {
                if s.phase != "ready" || s.duration_ms == 0 {
                    return None;
                }
                let revision = s.external_seek_revision;
                self.credits.with(|credits| {
                    credits
                        .run
                        .skip_target(
                            segments,
                            &credits.prefs,
                            s.position_ms as f64 / 1000.,
                            s.duration_ms as f64 / 1000.,
                            revision,
                        )
                        .map(|end| (end, revision))
                })
            })
        });
        if let Some((end, revision)) = target {
            self.seek_to(end);
            self.credits
                .with(|credits| credits.run.did_skip(end, revision));
            self.message("已自动跳过标记片段");
        }
    }

    fn active_skip(self) -> Option<PgcSegment> {
        if self.access.get().is_limited()
            || self.menu.get().is_some()
            || self.scrub.with(Option::is_some)
            || self.error.with(Option::is_some)
            || self.tool.get().is_some()
        {
            return None;
        }
        let (position, duration) = self.status.with(|s| {
            (s.output_ready() && !s.released && s.phase == "ready")
                .then_some((s.position_ms as f64 / 1000., s.duration_ms as f64 / 1000.))
        })?;
        self.catalog.with(|session| {
            let clips = session.as_ref()?.segments();
            self.credits.with(|credits| {
                credits
                    .run
                    .manual(clips, &credits.prefs, position, duration)
                    .find_map(|(clip, behavior)| match (clip, behavior) {
                        (Segment::Pgc(pgc), Behavior::Skip(interval))
                            if interval.end() - position > 1. =>
                        {
                            Some(PgcSegment {
                                kind: pgc.kind,
                                interval,
                            })
                        }
                        _ => None,
                    })
            })
        })
    }

    pub(super) fn credit_marks(self) -> impl IntoElement {
        let media = computed(move || {
            self.status.with(|s| {
                (s.output_ready() && !s.released && s.duration_ms > 0)
                    .then_some((s.id, s.duration_ms))
            })
        });
        dynamic(move || {
            let (_, duration) = media.get()?;
            let duration = duration as f64 / 1000.;
            self.catalog.with(|session| {
                let clips = session.as_ref()?.segments();
                self.credits.with(|credits| {
                    let mut marks = clips
                        .visible(&credits.prefs, duration)
                        .filter_map(|(clip, behavior, _)| {
                            let (Segment::Pgc(pgc), Behavior::Skip(interval)) = (clip, behavior)
                            else {
                                return None;
                            };
                            let id = match pgc.kind {
                                PgcKind::Opening => "credit-opening",
                                PgcKind::Ending => "credit-ending",
                            };
                            Some(
                                view()
                                    .absolute()
                                    .h_full()
                                    .test_id(id)
                                    .left(relative((interval.start() / duration) as f32))
                                    .w(relative(
                                        ((interval.end() - interval.start()) / duration) as f32,
                                    ))
                                    .bg(rgb(0x47d4be)),
                            )
                        })
                        .take(32)
                        .peekable();
                    marks.peek()?;
                    Some(view().absolute().inset_0().children(marks))
                })
            })
        })
    }

    pub(super) fn skip_credits(self) -> bool {
        let Some(segment) = untracked(move || self.active_skip()) else {
            return false;
        };
        self.seek_to(segment.interval.end());
        self.message(format!("已跳过{}", segment.kind.label()));
        true
    }

    pub(super) fn skip_button(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let active = computed(move || self.active_skip());
        dynamic(move || {
            let kind = active.get()?.kind;
            let title = match kind {
                PgcKind::Opening => "跳过片头",
                PgcKind::Ending => "跳过片尾",
            };
            Some(
                view()
                    .test_id("skip-credits")
                    .absolute()
                    .right(move || {
                        px(if self.full.get() {
                            ctx.get().fullscreen_hud_insets().right
                        } else {
                            tokens::space::LG
                        })
                    })
                    .bottom(move || {
                        let base = if self.full.get() {
                            ctx.get().fullscreen_hud_insets().bottom
                        } else {
                            0.
                        };
                        px(base + if self.tools.get() { 96. } else { 22. })
                    })
                    .role(AccessibilityRole::Button)
                    .label(title)
                    .rounded(px(tokens::radius::MD))
                    .border(move || px(kit::focus::focus_border_width(ctx.get())))
                    .border_color(rgb(tokens::FOCUS_RING))
                    .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::DRAWER_ALPHA))
                    .px(px(tokens::space::MD + 2.))
                    .h(move || {
                        px(tokens::ControlScale::for_distance(ctx.get().distance).pill_height)
                    })
                    .justify_center()
                    .on_press(move || {
                        self.skip_credits();
                    })
                    .child(
                        text(move || {
                            if ctx.get().shows_focus_ring() {
                                format!("↑  {title}")
                            } else {
                                title.to_owned()
                            }
                        })
                        .text_size(move || {
                            px(tokens::TypeScale::for_distance(ctx.get().distance).label)
                        })
                        .text_color(rgb(tokens::player::INK))
                        .number_of_lines(1),
                    ),
            )
        })
    }
}
