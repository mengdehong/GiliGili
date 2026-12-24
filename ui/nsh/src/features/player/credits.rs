use app_core::segments::{
    Behavior, Clip as Segment, Clips, Effect, PgcKind, Preferences, SegmentRun,
};
use ui_model::format::format_time;

use super::*;

#[derive(Clone, Copy)]
pub(super) struct Credits {
    prefs: Stored<Preferences>,
    run: Stored<SegmentRun>,
    request: Task,
    revision: Signal<u64>,
    pub(super) muted: Signal<bool>,
    targets: Stored<(i64, Vec<f64>)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Manual {
    label: &'static str,
    behavior: Behavior,
}

fn short_label(clip: Segment<'_>) -> &'static str {
    match clip {
        Segment::Pgc(pgc) => match pgc.kind {
            PgcKind::Opening => "片头",
            PgcKind::Ending => "片尾",
        },
        _ => clip.label(),
    }
}

impl Credits {
    pub(super) fn new(prefs: Preferences) -> Self {
        Self {
            prefs: stored(prefs),
            run: stored(SegmentRun::default()),
            request: Task::new(),
            revision: signal(0),
            muted: signal(false),
            targets: stored((0, Vec::new())),
        }
    }

    pub(super) fn reset(self, changed: bool) {
        self.request.cancel();
        self.targets.replace((0, Vec::new()));
        if changed {
            self.run.replace(SegmentRun::default());
        } else {
            self.run.with(|run| run.set_muted(false));
        }
        self.muted.set(false);
    }

    pub(super) fn release(self) {
        self.run.with(|run| run.clear_mutes());
        self.set_muted(false);
    }

    pub(super) fn seek_started(self) {
        self.run.with(|run| run.seek_started());
        self.set_muted(false);
    }

    fn set_muted(self, muted: bool) {
        if self.run.with(|run| run.set_muted(muted)) {
            self.muted.set(muted);
        }
    }

    fn manual(self, clips: &Clips, position: f64, duration: f64) -> Option<Manual> {
        self.prefs.with(|prefs| {
            self.run.with(|run| {
                run.manual(clips, prefs, position, duration)
                    .find(|(_, behavior)| {
                        behavior
                            .interval()
                            .is_some_and(|span| span.end() - position > 1.)
                    })
                    .map(|(clip, behavior)| Manual {
                        label: short_label(clip),
                        behavior,
                    })
            })
        })
    }
}

impl Player {
    pub(super) fn load_community(self) {
        if !self.credits.prefs.with(|p| p.enabled) {
            return;
        }
        let detail = self.detail.get();
        let Some(target) = self
            .catalog
            .with(|session| session.as_ref()?.community_target(&detail))
        else {
            return;
        };
        let client = self.shell.client.get();
        self.credits.request.start(async move {
            let clips = match client.community_segments(target.clone()).await {
                Ok(segments) if !segments.is_empty() => segments,
                Ok(_) => return,
                Err(error) => {
                    log::warn!("community segments unavailable ({})", error.diagnostic());
                    return;
                }
            };
            let attached = self.catalog.with(|session| {
                session
                    .as_mut()
                    .is_some_and(|s| s.set_community(&self.detail.get(), &target, clips))
            });
            if attached {
                self.credits.revision.update(|r| *r += 1);
                self.check_credits();
            }
        });
    }

    pub(super) fn check_credits(self) {
        if self.pending_seek.get().is_some()
            || self.scrub.with_untracked(Option::is_some)
            || self.error.with_untracked(Option::is_some)
            || self.downloading.get_untracked()
            || self.access.get_untracked().is_limited()
            || self.shell.in_pip.get_untracked()
            || self.selecting()
            || untracked(lifecycle) == Lifecycle::Background
        {
            self.credits.set_muted(false);
            return;
        }
        let result = self.catalog.with(|session| {
            let clips = session.as_ref()?.segments();
            if clips.pgc.is_empty() && clips.community.is_empty() {
                return None;
            }
            self.status.with_untracked(|s| {
                if s.phase != "ready"
                    || !s.output_ready()
                    || !s.foreground
                    || s.released
                    || s.duration_ms == 0
                {
                    return None;
                }
                let revision = s.external_seek_revision;
                let position = s.position_ms as f64 / 1000.;
                let duration = s.duration_ms as f64 / 1000.;
                self.credits.prefs.with(|prefs| {
                    self.credits.run.with(|run| {
                        let effect =
                            run.effect_at(clips, prefs, position, duration, revision, s.playing);
                        Some((effect, revision))
                    })
                })
            })
        });
        match result {
            Some((Effect::Skip(end), revision)) => {
                self.seek_to(end);
                self.credits.run.with(|run| run.did_skip(end, revision));
                self.message("已自动跳过标记片段");
            }
            Some((Effect::Mute(muted), _)) => self.credits.set_muted(muted),
            None => {}
        }
    }

    fn active_skip(self) -> Option<Manual> {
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
        self.credits.revision.get();
        self.credits.muted.get();
        self.catalog.with(|session| {
            self.credits
                .manual(session.as_ref()?.segments(), position, duration)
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
            self.credits.revision.get();
            let duration = duration as f64 / 1000.;
            self.catalog.with(|session| {
                let clips = session.as_ref()?.segments();
                self.credits.prefs.with(|prefs| {
                    let mut marks = clips
                        .visible(prefs, duration)
                        .take(96)
                        .map(|(clip, behavior, _)| {
                            let (id, color) = match clip {
                                Segment::Pgc(pgc) => (
                                    match pgc.kind {
                                        PgcKind::Opening => "credit-opening",
                                        PgcKind::Ending => "credit-ending",
                                    },
                                    0x47d4be,
                                ),
                                Segment::Community(segment) => (
                                    "credit-community",
                                    ui_model::design::theme::segment_color(segment.spec.category()),
                                ),
                            };
                            let [start, end] = behavior.times(duration);
                            let width = ((end - start) / duration).clamp(0.003, 1.);
                            view()
                                .absolute()
                                .h_full()
                                .test_id(id)
                                .left(relative((start / duration).min(1. - width) as f32))
                                .w(relative(width as f32))
                                .bg(rgb(color))
                        })
                        .peekable();
                    marks.peek()?;
                    Some(view().absolute().inset_0().children(marks))
                })
            })
        })
    }

    pub(super) fn has_markers(self) -> bool {
        let duration = self.status.with_untracked(|s| s.duration_ms as f64 / 1000.);
        self.catalog.with(|session| {
            session.as_ref().is_some_and(|s| {
                self.credits
                    .prefs
                    .with(|p| s.segments().visible(p, duration).next().is_some())
            })
        })
    }

    pub(super) fn marker_labels(self) -> Vec<String> {
        let (id, duration) = self
            .status
            .with_untracked(|s| (s.id, s.duration_ms as f64 / 1000.));
        let mut items: Vec<_> = self.catalog.with(|session| {
            let Some(session) = session else {
                return Vec::new();
            };
            self.credits.prefs.with(|prefs| {
                session
                    .segments()
                    .visible(prefs, duration)
                    .take(96)
                    .map(|(clip, behavior, policy)| {
                        let [start, end] = behavior.times(duration);
                        let time = match behavior {
                            Behavior::Full => "整段".into(),
                            Behavior::Poi(_) => format_time(start),
                            _ => format!("{}–{}", format_time(start), format_time(end)),
                        };
                        let action = policy.action_label(behavior.action());
                        (start, format!("{time}  {} · {action}", short_label(clip)))
                    })
                    .collect()
            })
        });
        items.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (starts, labels) = items.into_iter().unzip();
        self.credits.targets.replace((id, starts));
        labels
    }

    pub(super) fn choose_marker(self, index: usize) {
        let (id, starts) = self.credits.targets.replace((0, Vec::new()));
        if id == self.id.get()
            && let Some(&seconds) = starts.get(index)
        {
            self.seek_to(seconds);
        }
    }

    pub(super) fn skip_credits(self) -> bool {
        let Some(segment) = untracked(move || self.active_skip()) else {
            return false;
        };
        match segment.behavior {
            Behavior::Skip(interval) => self.seek_to(interval.end()),
            Behavior::Mute(interval) => {
                self.credits.run.with(|run| run.manual_mute(interval));
                self.credits.set_muted(true);
            }
            _ => return false,
        }
        self.message(format!(
            "已{}{}",
            segment.behavior.action().label(),
            segment.label
        ));
        true
    }

    pub(super) fn skip_button(self) -> impl IntoElement {
        let ctx = self.shell.ui_ctx;
        let active = computed(move || self.active_skip());
        dynamic(move || {
            let segment = active.get()?;
            let title = format!("{}{}", segment.behavior.action().label(), segment.label);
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
                    .label(title.clone())
                    .rounded(px(tokens::radius::MD))
                    .border(move || px(kit::focus::focus_border_width(ctx.get())))
                    .border_color(tokens::FOCUS_RING)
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
