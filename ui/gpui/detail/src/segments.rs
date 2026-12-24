mod panel;

use ui_core::network::{Priority, ReadExecutor};
use std::{num::NonZeroU64, time::Instant};

use app_core::{
    RequestError,
    links::Bvid,
    segments::{Behavior, Clip, Clips, Connection, PgcSegment, Preferences, SegmentRun},
};
use gpui_kit::{Context, Entity, Rgba, Task, rgb};

use media_core::playback::Phase;
use media_output::Command;

use super::{DetailView, Playback, Progress};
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
        let Playback::Active { status, progress, .. } = &self.playback else {
            return;
        };
        if !matches!(progress, Progress::Following) || status.confirmed_position.is_none() {
            return;
        }
        let (position, duration, revision) = (status.position, status.duration, status.seek_revision);
        if let Some(preview) = &self.segments.preview {
            if revision >= preview.revision && (position >= preview.end || status.phase == Phase::Ended)
            {
                self.cancel_segment_preview();
            }
            return;
        }
        if self.editing_segments() || self.interaction_waiting() {
            self.set_segment_mute(false);
            return;
        }
        if status.phase == Phase::Ended {
            self.release_segment_effects();
            return;
        }
        let playing = status.phase == Phase::Playing;
        let Segments { clips, prefs, run, .. } = &mut self.segments;
        if playing && let Some(end) = run.skip_target(clips, prefs, position, duration, revision) {
            self.seek_to(end);
            self.segments.run.did_skip(end, self.seek_revision);
            return;
        }
        let muted = run.mute_at(clips, prefs, position, duration, playing);
        self.set_segment_mute(muted);
    }

    fn set_segment_mute(&mut self, muted: bool) {
        if self.segments.run.set_muted(muted)
            && let Playback::Active { player, .. } = &self.playback
        {
            player.send(Command::SetSegmentMute(muted));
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
            && let Playback::Active { player, .. } = &self.playback
        {
            player.send(Command::SetPaused(true));
        }
    }

    fn preview_segment(&mut self, start: f64, end: f64) {
        self.seek_to(start);
        if let Playback::Active {
            player,
            progress: Progress::Seeking { revision, .. },
            ..
        } = &self.playback
        {
            self.segments.preview = Some(Preview { end, revision: *revision });
            player.send(Command::SetPaused(false));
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
        let status = match &self.playback {
            Playback::Active { status, progress: Progress::Following, .. }
                if status.confirmed_position.is_some()
                    && !self.editing_segments()
                    && !self.interaction_waiting()
                    && !self.previewing_segment() =>
            {
                Some(status)
            }
            _ => None,
        };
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
