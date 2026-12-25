use std::{
    io,
    time::{Duration, Instant},
};
use app_core::pgc::{SeasonKind, SeasonLink};
use gpui_kit::{Bounds, Context, Div, Pixels, Stateful, Window, canvas, prelude::*};
use media_core::playback::Phase;
use media_output::Update;
use super::{DetailView, Playback};

#[derive(Clone, Copy, Debug)]
pub enum Step {
    Open,
    Forward,
    Backward,
    Refresh,
}

pub struct Sample {
    pub step: Step,
    pub target: f64,
    pub position: Option<f64>,
    pub frames: Vec<Duration>,
    pub av_offsets_ms: Vec<f64>,
    pub(super) player_started: bool,
    started: Instant,
    revision: Option<u64>,
}

impl Sample {
    pub fn window(&self) -> Duration {
        Duration::from_secs(match self.step {
            Step::Open | Step::Refresh => 3,
            Step::Forward | Step::Backward => 2,
        })
    }

    pub(super) fn record(&mut self, update: &Update) {
        if matches!(self.step, Step::Refresh) && !self.player_started {
            return;
        }
        let time = self.started.elapsed();
        if let Some(status) = &update.status
            && status.phase == Phase::Playing
            && self.revision.is_none_or(|revision| status.seek_revision == revision)
            && let Some(position) = status.confirmed_position
        {
            self.position.get_or_insert(position.as_secs_f64());
        }
        if self.revision.is_some() && self.position.is_none() {
            return;
        }
        if update.frame.is_some() {
            self.frames.push(time);
        }
        if let Some(first) = self.frames.first()
            && time - *first <= self.window()
            && let Some(status) = &update.status
            && status.phase == Phase::Playing
            && let Some(offset) = status.stats.av_offset_seconds
        {
            self.av_offsets_ms.push(offset.abs() * 1000.);
        }
    }
}

pub struct ControlSample {
    pub timeline: gpui_kit::Bounds<gpui_kit::Pixels>,
    pub shown: bool,
    pub holding: bool,
    pub dragging: bool,
    pub revision: u64,
}

impl DetailView {
    pub fn sampled_episodes(&self) -> gpui_kit::ScrollHandle {
        self.episode_scroll_handle()
    }

    pub fn sampled_volume(&self) -> (u16, bool) {
        (
            self.player_volume().level,
            self.control_menu.is_open_for(super::chrome::ControlPanel::Volume),
        )
    }

    pub fn sample_controls(&self, window: &Window, cx: &gpui_kit::App) -> ControlSample {
        ControlSample {
            timeline: self.slider.read(cx).bounds(),
            shown: self.controls_shown(window),
            holding: self.speed_hold.applied(),
            dragging: matches!(
                self.playback,
                Playback::Active { progress: super::Progress::Dragging(_), .. }
            ),
            revision: self.seek_revision,
        }
    }

    pub fn begin_sample(
        &mut self,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let started = Instant::now();
        let mut revision = None;
        let target = match step {
            Step::Open => {
                if let Playback::Active { player, .. } = &self.playback {
                    player.output_gate().set_video_visible(true);
                }
                0.
            }
            Step::Forward | Step::Backward => {
                let delta = if matches!(step, Step::Forward) { 5. } else { -5. };
                let jump = self
                    .seek_relative(delta, cx)
                    .ok_or_else(|| io::Error::other("无法跳转"))?;
                if (jump.to - jump.from - delta).abs() > 0.001 {
                    return Err(io::Error::other("视频剩余时长不足以跳转 5 秒"));
                }
                revision = Some(self.seek_revision);
                jump.to
            }
            Step::Refresh => {
                let Playback::Active { status, .. } = &self.playback else {
                    return Err(io::Error::other("刷新时未在播放"));
                };
                if self.playback_kind().is_local_file() {
                    0.
                } else {
                    status.position
                }
            }
        };
        self.probe = Some(Sample {
            step,
            target,
            revision,
            started,
            player_started: false,
            position: None,
            frames: Vec::new(),
            av_offsets_ms: Vec::new(),
        });
        if matches!(step, Step::Refresh) {
            self.refresh_page(window, cx);
        }
        Ok(())
    }

    pub fn sampled_video(&self) -> Option<&app_core::links::VideoId> {
        self.mode.video_link().map(|link| &link.id)
    }

    pub fn sampled_cached(&self) -> Option<&app_core::offline::Key> {
        Some(self.mode.cached()?.playlist.current())
    }

    pub fn player_running(&self) -> bool {
        matches!(&self.playback,Playback::Active { player, .. } if player.is_running())
    }

    pub fn sampled_frames(&self) -> usize {
        self.probe.as_ref().map_or(0, |sample| sample.frames.len())
    }

    pub fn take_sample(&mut self) -> io::Result<Option<Sample>> {
        let sample = self.probe.as_ref().ok_or_else(|| io::Error::other("尚未开始采样"))?;
        if matches!(self.playback, Playback::Failed { .. })
            || matches!(self.detail, ui_core::snapshot::Load::Failed(_))
        {
            return Err(io::Error::other(format!("{:?} 加载失败", sample.step)));
        }
        if sample.started.elapsed() > Duration::from_secs(30) {
            return Err(io::Error::other(format!(
                "{:?} 超时，收到 {} 帧，确认位置 {:?}",
                sample.step,
                sample.frames.len(),
                sample.position
            )));
        }
        if let [first, .., last] = sample.frames.as_slice()
            && *last - *first >= sample.window()
        {
            return Ok(self.probe.take());
        }
        Ok(None)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RelatedTarget {
    Video(app_core::links::Bvid),
    Finished(app_core::links::Bvid),
    Season(std::num::NonZeroU64),
}

#[derive(Clone, Copy)]
pub enum RelatedState {
    Loading,
    Empty,
    Restricted,
    Failed,
}

#[derive(Clone, Default)]
pub struct RelatedRows {
    pub reference: bool,
    pub wrong_renderer: bool,
    pub app_views: Vec<gpui_kit::EntityId>,
    pub status: Option<Bounds<Pixels>>,
    pub retry: Option<Bounds<Pixels>>,
    pub rows: Vec<(RelatedTarget, Bounds<Pixels>)>,
    pub player_tab: Option<Bounds<Pixels>>,
    pub expected_cards: Option<usize>,
    pub overlay: Option<Bounds<Pixels>>,
    pub replay: Option<Bounds<Pixels>>,
}
impl gpui_kit::Global for RelatedRows {}

pub(super) fn track_related_tab(strip: Div, index: Option<usize>, cx: &gpui_kit::App) -> Div {
    if !cx.has_global::<RelatedRows>() {
        return strip;
    }
    strip.on_children_prepainted(move |bounds, _, cx| {
        cx.global_mut::<RelatedRows>().player_tab = index.and_then(|i| bounds.get(i).copied());
    })
}

pub(super) fn track_related(
    tile: Stateful<Div>,
    index: usize,
    id: RelatedTarget,
    cx: &gpui_kit::App,
) -> Stateful<Div> {
    let finished = matches!(id, RelatedTarget::Finished(_));
    if !cx
        .try_global::<RelatedRows>()
        .is_some_and(|sample| sample.expected_cards.is_some() == finished)
    {
        return tile;
    }
    tile.child(
        canvas(
            move |bounds, window, cx| {
                let region = if finished {
                    ui_kit::gallery::probe::current_region(window, cx)
                } else {
                    None
                };
                let sample = cx.global_mut::<RelatedRows>();
                if index == 0 {
                    sample.rows.clear();
                    sample.wrong_renderer = false;
                    if finished {
                        sample.app_views.clear();
                    }
                }
                if let Some(host) = region
                    && !sample.app_views.contains(&host)
                {
                    sample.app_views.push(host);
                }
                sample.wrong_renderer |= sample.reference == region.is_some();
                sample.rows.push((id, bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
    )
}

impl DetailView {
    pub fn seek_to_last_second(&mut self, replay: Option<u64>, cx: &mut Context<Self>) -> bool {
        let Some(status) = self.sample_status() else {
            return false;
        };
        if let Some(revision) = replay
            && (status.seek_revision <= revision
                || status.confirmed_position.is_none_or(|p| p > Duration::from_secs(3)))
        {
            return false;
        }
        let target = status.duration - 1.;
        if status.phase != Phase::Playing || target <= 0. || self.seek_to(target).is_none() {
            return false;
        }
        cx.notify();
        true
    }

    pub fn sampled_season(&self, link: SeasonLink) -> Option<SeasonKind> {
        let season = self.mode.season()?;
        (link == SeasonLink::Season(season.work.id) || link == SeasonLink::Episode(season.episode().id))
            .then_some(season.work.kind)
    }

    pub fn sampled_recommendation_count(&self) -> usize {
        match self.mode.season() {
            Some(season) => match &season.recommendations {
                super::pgc::SeasonRecommendations::Ready { cards, .. } => cards.len(),
                _ => 0,
            },
            None => self.related_cards().len(),
        }
    }

    pub fn pause_autoplay(&mut self) {
        self.play_on_load = false;
    }

    pub fn sampled_palette(&self) -> ui_kit::ui::Palette {
        self.palette
    }

    pub fn focus_related(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.related_cards().get(index) {
            self.focus_sidebar_row(super::episodes::SidebarRow::Related(card.bvid.clone()), window, cx);
        }
    }

    pub fn selected_related(&self, window: &Window) -> Option<app_core::links::Bvid> {
        match self.keyboard_sidebar_row(true, window)? {
            super::episodes::SidebarRow::Related(id) => Some(id),
            _ => None,
        }
    }

    pub fn related_open_hint(&self) -> bool {
        use ui_core::shortcuts::{FixedAction, SidebarCommand};
        !self
            .list_hints
            .keys(FixedAction::Sidebar(SidebarCommand::Open))
            .is_empty()
    }

    pub fn narrow_recommendations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.narrow_content_tab = super::NarrowContentTab::Related;
        window.focus(&self.narrow_tabs_focus, cx);
        cx.notify();
    }

    pub fn sampled_related(
        &self,
        cx: &gpui_kit::App,
    ) -> (&[app_core::VideoCard], gpui_kit::ScrollHandle) {
        let scroll = if self.player_sidebar_related_visible() {
            &self.player_related_scroll
        } else if self.has_sidebar_column(cx) {
            &self.sidebar_scroll
        } else {
            &self.scroll
        };
        (self.related_cards(), scroll.clone())
    }
}
