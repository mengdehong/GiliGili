mod panel;

use ui_core::network::{Priority, ReadExecutor};
use ui_core::time::Instant;
use std::num::NonZeroU64;

use app_core::{
    RequestError,
    links::Bvid,
    segments::{Behavior, Clip, Clips, Connection, Effect, PgcSegment, Preferences, SegmentRun},
};
use gpui_kit::{Context, Entity, Rgba, Task, rgb};

use media_core::playback::Phase;
use media_output::Command;

use super::{DetailView, Progress};
use ui_core::sponsor;
use ui_kit::ui::{Palette, theme::segment_color};

#[derive(Clone, PartialEq, Eq)]
struct Video {
    bvid: Bvid,
    cid: NonZeroU64,
    is_pgc: bool,
}

#[derive(Default)]
pub(super) struct Segments {
    prefs: Preferences,
    video: Option<Video>,
    clips: Clips,
    request: Option<Task<()>>,
    error: Option<RequestError>,
    run: SegmentRun,
    panel: panel::Panel,
    preview: Option<Preview>,
}

struct Preview {
    end: f64,
    revision: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SegmentMarker {
    pub behavior: Behavior,
    pub label: &'static str,
    pub color: Rgba,
}

impl DetailView {
    pub(super) fn sponsor_changed(&mut self, state: Entity<Connection>, cx: &mut Context<Self>) {
        if state.read(cx).issue().is_none() {
            self.segments.error = None;
        }
        cx.notify();
    }

    pub(super) fn segment_notice(&self, cx: &Context<Self>) -> Option<sponsor::Notice> {
        self.segments
            .community_enabled()
            .then(|| sponsor::notice(&self.segments.prefs, cx))
            .flatten()
    }

    pub fn set_segment_preferences(&mut self, prefs: &Preferences, cx: &mut Context<Self>) {
        if &self.segments.prefs == prefs {
            return;
        }
        let reload =
            self.segments.prefs.enabled != prefs.enabled || self.segments.prefs.server != prefs.server;
        let changed_server = self.segments.prefs.server != prefs.server;
        self.release_segment_effects();
        self.segments.prefs = prefs.clone();
        if reload {
            self.segments.request.take();
            self.segments.clips.community.clear();
            self.segments.error = None;
            if changed_server {
                self.segments.run.forget_community();
            }
            if prefs.enabled {
                self.fetch_segments(false, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn select_segment_video(
        &mut self,
        bvid: Bvid,
        cid: NonZeroU64,
        is_pgc: bool,
        cx: &mut Context<Self>,
    ) {
        let video = Video { bvid, cid, is_pgc };
        if self.segments.video.as_ref() != Some(&video) {
            self.clear_segments();
            self.segments.video = Some(video);
            if self.segments.prefs.enabled {
                self.fetch_segments(false, cx);
            }
        }
    }

    pub(super) fn set_pgc_segments(&mut self, pgc: Vec<PgcSegment>) {
        self.segments.clips.pgc = pgc;
    }

    pub(super) fn clear_segments(&mut self) {
        self.cancel_segment_preview();
        self.release_segment_effects();
        self.segments.request.take();
        self.segments.video = None;
        self.segments.clips = Clips::default();
        self.segments.run = SegmentRun::default();
        self.segments.error = None;
        self.segments.panel = panel::Panel::default();
    }

    fn fetch_segments(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let Some(video) = self
            .segments
            .video
            .clone()
            .filter(|_| self.segments.community_enabled())
        else {
            return;
        };
        let Some(server) = self.segments.prefs.configured_server() else {
            return;
        };
        let Some(attempt) =
            sponsor::connection(cx).update(cx, |state, _| state.begin(&server, Instant::now()))
        else {
            return;
        };
        self.segments.error = None;
        let api = self.api.clone();
        self.segments.request = Some(cx.spawn(async move |view, cx| {
            let response = cx
                .background_executor()
                .spawn_read(Priority::page(!refresh), async move {
                    api.segments()
                        .community_segments(&server, &video.bvid, video.cid, refresh)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                sponsor::finish(attempt, response.as_ref().map(|_| ()).map_err(|error| *error), cx);
                view.segments.request = None;
                match response {
                    Ok(clips) => view.segments.clips.community = clips,
                    Err(error) => view.segments.error = Some(error.into()),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn update_segments(&mut self) {
        let Some(active) = self.playback.active() else {
            return;
        };
        if !matches!(active.progress, Progress::Following) || active.status.confirmed_position.is_none()
        {
            return;
        }
        let status = &active.status;
        let (position, duration, revision) = (status.position, status.duration, status.seek_revision);
        let ended = status.phase == Phase::Ended;
        let playing = status.phase == Phase::Playing;
        if let Some(preview) = &self.segments.preview {
            if revision >= preview.revision && (position >= preview.end || ended) {
                self.cancel_segment_preview();
            }
            return;
        }
        if self.editing_segments() || self.interaction_waiting() {
            self.set_segment_mute(false);
            return;
        }
        if ended {
            self.release_segment_effects();
            return;
        }
        let Segments { clips, prefs, run, .. } = &mut self.segments;
        match run.effect_at(clips, prefs, position, duration, revision, playing) {
            Effect::Skip(end) => {
                self.seek_to(end);
                self.segments.run.did_skip(end, self.seek_revision);
            }
            Effect::Mute(muted) => self.set_segment_mute(muted),
        }
    }

    fn set_segment_mute(&mut self, muted: bool) {
        if self.segments.run.set_muted(muted)
            && let Some(active) = self.playback.active()
        {
            active.player.send(Command::SetSegmentMute(muted));
        }
    }

    pub(super) fn moving_segment_position(&mut self) {
        self.segments.run.seek_started();
        self.set_segment_mute(false);
    }

    pub(super) fn release_segment_effects(&mut self) {
        self.segments.run.clear_mutes();
        self.moving_segment_position();
    }

    pub(super) fn previewing_segment(&self) -> bool {
        self.segments.preview.is_some()
    }

    pub(super) fn cancel_segment_preview(&mut self) {
        if self.segments.preview.take().is_some()
            && let Some(active) = self.playback.active()
        {
            active.player.send(Command::SetPaused(true));
        }
    }

    fn preview_segment(&mut self, start: f64, end: f64) {
        self.seek_to(start);
        if let Some(active) = self.playback.active()
            && let Progress::Seeking { revision, .. } = active.progress
        {
            self.segments.preview = Some(Preview { end, revision });
            active.player.send(Command::SetPaused(false));
        }
    }

    pub(super) fn skip_manual_segment(&mut self) -> bool {
        let Some(Behavior::Skip(interval)) = self
            .manual_segments()
            .find(|behavior| matches!(behavior, Behavior::Skip(_)))
        else {
            return false;
        };
        self.seek_to(interval.end());
        true
    }

    pub(super) fn manual_skip_available(&self) -> bool {
        self.manual_segments()
            .any(|behavior| matches!(behavior, Behavior::Skip(_)))
    }

    pub(super) fn manual_segment(&self) -> Option<Behavior> {
        self.manual_segments().next()
    }

    fn manual_segments(&self) -> impl Iterator<Item = Behavior> {
        let status = self
            .playback
            .active()
            .filter(|active| {
                matches!(active.progress, Progress::Following)
                    && active.status.confirmed_position.is_some()
                    && !self.editing_segments()
                    && !self.interaction_waiting()
                    && !self.previewing_segment()
            })
            .map(|active| active.status.as_ref());
        status.into_iter().flat_map(|status| {
            self.segments
                .run
                .manual(&self.segments.clips, &self.segments.prefs, status.position, status.duration)
                .map(|(_, behavior)| behavior)
        })
    }

    fn use_manual_segment(&mut self) {
        match self.manual_segment() {
            Some(Behavior::Skip(interval)) => {
                self.seek_to(interval.end());
            }
            Some(Behavior::Mute(interval)) => {
                self.segments.run.manual_mute(interval);
                self.set_segment_mute(true);
            }
            _ => {}
        }
    }

    pub(super) fn segment_markers(&self, duration: f64) -> impl Iterator<Item = SegmentMarker> {
        self.segments
            .clips
            .visible(&self.segments.prefs, duration)
            .map(|(clip, behavior, _)| SegmentMarker {
                behavior,
                label: clip.label(),
                color: match clip {
                    Clip::Community(segment) => segment_color(segment.spec.category()),
                    Clip::Pgc(_) => rgb(Palette::DARK.success.ink),
                },
            })
    }
}

impl Segments {
    fn community_enabled(&self) -> bool {
        self.prefs.enabled && self.video.as_ref().is_some_and(|video| !video.is_pgc)
    }
}
