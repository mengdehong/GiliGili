use app_core::segments::{
    Action, Behavior, Category, Clip as Segment, Clips, Effect, PgcKind, Preferences, SegmentRun,
    SegmentSpec, Vote,
};
use ui_model::format::{format_time, parse_time};

use crate::kit::{
    controls::{ButtonVariant, button},
    sheet::{SheetConfig, adaptive_sheet},
};

use super::*;

const PREVIEW_LEAD_IN: f64 = 2.0;
const PREVIEW_TAIL: f64 = 2.0;

#[derive(Clone, Debug, PartialEq, Eq)]
enum PanelMode {
    List,
    Editor,
    CategoryPicker {
        uuid: String,
        current: Category,
        action: Action,
        summary: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PanelFeedback {
    Notice(String),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Draft {
    category: Category,
    action: Action,
    start: String,
    end: String,
}

impl Draft {
    fn at(position: f64) -> Self {
        let time = format_time(position.max(0.));
        Self {
            category: Category::Sponsor,
            action: Action::Skip,
            start: time.clone(),
            end: time,
        }
    }

    fn set_category(&mut self, category: Category) {
        self.category = category;
        if !category.actions().contains(&self.action) {
            self.action = category.actions()[0];
        }
    }

    fn set_action(&mut self, action: Action) {
        if self.category.actions().contains(&action) {
            self.action = action;
        }
    }

    fn mark_start(&mut self, position: f64) {
        self.start = format_time(position.max(0.));
    }

    fn mark_end(&mut self, position: f64) {
        self.end = format_time(position.max(0.));
    }

    fn adjust_start(&mut self, delta: f64, duration: f64) {
        self.start = adjust_timestamp(&self.start, 0., delta, duration);
    }

    fn adjust_end(&mut self, delta: f64, duration: f64) {
        let fallback = parse_time(&self.start).unwrap_or(0.);
        self.end = adjust_timestamp(&self.end, fallback, delta, duration);
    }

    fn validate(&self, duration: f64) -> Result<SegmentSpec, &'static str> {
        if !duration.is_finite() || duration <= 0. {
            return Err("当前无法确定视频时长。");
        }
        let start = if self.action == Action::Full {
            0.
        } else {
            let parsed = parse_time(&self.start).ok_or("请输入有效的开始时间（秒或 分:秒）。")?;
            if parsed > duration + 0.0005 {
                return Err("开始时间不能超过视频时长。");
            }
            parsed.min(duration)
        };
        let end = match self.action {
            Action::Full | Action::Poi => start,
            Action::Skip | Action::Mute => {
                let parsed = parse_time(&self.end).ok_or("请输入有效的结束时间（秒或 分:秒）。")?;
                if parsed > duration + 0.0005 {
                    return Err("结束时间不能超过视频时长。");
                }
                let clamped = parsed.min(duration);
                if clamped <= start {
                    return Err("结束时间必须晚于开始时间。");
                }
                clamped
            }
        };
        SegmentSpec::new(self.category, self.action, [start, end])
            .ok_or("请检查片段类别、行为与时间范围。")
    }
}

fn adjust_timestamp(current: &str, fallback: f64, delta: f64, duration: f64) -> String {
    let base = parse_time(current).unwrap_or(fallback);
    let max = if duration.is_finite() && duration > 0. {
        duration
    } else {
        f64::INFINITY
    };
    let next = (base + delta).clamp(0., max);
    format_time(next)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PreviewStep {
    None,
    Seek(f64),
    Mute(bool),
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PreviewKind {
    Skip {
        start: f64,
        end: f64,
        cut_done: bool,
    },
    Mute {
        start: f64,
        end: f64,
    },
    Range,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Preview {
    kind: PreviewKind,
    start_at: f64,
    stop_at: f64,
}

impl Preview {
    fn from_spec(spec: SegmentSpec, duration: f64) -> Option<Self> {
        if !duration.is_finite() || duration <= 0. {
            return None;
        }
        let (kind, start_at, stop_at) = match spec.behavior() {
            Behavior::Skip(interval) => (
                PreviewKind::Skip {
                    start: interval.start(),
                    end: interval.end(),
                    cut_done: false,
                },
                (interval.start() - PREVIEW_LEAD_IN).max(0.),
                (interval.end() + PREVIEW_TAIL).min(duration),
            ),
            Behavior::Mute(interval) => (
                PreviewKind::Mute {
                    start: interval.start(),
                    end: interval.end(),
                },
                (interval.start() - PREVIEW_LEAD_IN).max(0.),
                (interval.end() + PREVIEW_TAIL).min(duration),
            ),
            Behavior::Poi(point) => (
                PreviewKind::Range,
                (point - 1.0).max(0.),
                (point + 2.0).min(duration),
            ),
            Behavior::Full => (PreviewKind::Range, 0., duration.min(5.0)),
        };
        Some(Self {
            kind,
            start_at,
            stop_at,
        })
    }

    fn start_position(self) -> f64 {
        self.start_at
    }

    fn notice(self) -> String {
        match self.kind {
            PreviewKind::Skip { start, end, .. } => format!(
                "预览跳过：从 {} 播放，将在 {} → {} 跳转",
                format_time(self.start_at),
                format_time(start),
                format_time(end)
            ),
            PreviewKind::Mute { start, end } => format!(
                "预览静音：从 {} 播放，{}–{} 自动静音",
                format_time(self.start_at),
                format_time(start),
                format_time(end)
            ),
            PreviewKind::Range => format!(
                "预览片段：{}–{}",
                format_time(self.start_at),
                format_time(self.stop_at)
            ),
        }
    }

    fn tick(&mut self, position: f64, ended: bool) -> PreviewStep {
        if ended {
            return PreviewStep::Stop;
        }
        match &mut self.kind {
            PreviewKind::Skip {
                start,
                end,
                cut_done,
            } => {
                if !*cut_done && position >= *start {
                    *cut_done = true;
                    return PreviewStep::Seek(*end);
                }
                if *cut_done && position >= self.stop_at {
                    return PreviewStep::Stop;
                }
                PreviewStep::None
            }
            PreviewKind::Mute { start, end } => {
                if position >= self.stop_at {
                    return PreviewStep::Stop;
                }
                PreviewStep::Mute(position >= *start && position < *end)
            }
            PreviewKind::Range => {
                if position >= self.stop_at {
                    PreviewStep::Stop
                } else {
                    PreviewStep::None
                }
            }
        }
    }
}

fn compatible_categories(current: Category, action: Action) -> Vec<Category> {
    Category::ALL
        .into_iter()
        .filter(|&category| category != current && category.actions().contains(&action))
        .collect()
}

fn describe_time(behavior: Behavior, duration: f64) -> String {
    let [start, end] = behavior.times(duration);
    match behavior {
        Behavior::Full => "整段".into(),
        Behavior::Poi(_) => format_time(start),
        _ => format!("{}–{}", format_time(start), format_time(end)),
    }
}

fn describe_sponsor_error(error: &RequestError) -> String {
    match error {
        RequestError::Unavailable(message)
        | RequestError::InvalidResponse(message)
        | RequestError::Retryable(message) => message.clone(),
        _ => describe(error),
    }
}

#[derive(Clone)]
struct MarkerItem {
    start: f64,
    time: String,
    label: &'static str,
    action_label: &'static str,
    color: u32,
    behavior: Behavior,
    description: Option<String>,
    community: Option<(String, Category)>,
}

const SKIP_PROMPT_DURATION: Duration = Duration::from_secs(4);

#[derive(Clone, Copy)]
pub(super) struct Credits {
    prefs: Stored<Preferences>,
    run: Stored<SegmentRun>,
    request: Task,
    write: Task,
    prompt_timer: Task,
    prompt_active: Stored<Option<Behavior>>,
    prompt_dismissed: Signal<Option<Behavior>>,
    prompt_generation: Signal<u64>,
    revision: Signal<u64>,
    pub(super) muted: Signal<bool>,
    targets: Stored<(i64, Vec<f64>)>,
    mode: Signal<PanelMode>,
    draft_category: Signal<Category>,
    draft_action: Signal<Action>,
    draft_start: Signal<String>,
    draft_end: Signal<String>,
    busy: Signal<bool>,
    feedback: Signal<Option<PanelFeedback>>,
    preview: Stored<Option<Preview>>,
    previewing: Signal<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Manual {
    label: &'static str,
    behavior: Behavior,
}

#[derive(Clone, Copy)]
struct SkipGate {
    is_tv: bool,
    fullscreen: bool,
    surface: PlayerSurface,
    tool_focused: bool,
    access_limited: bool,
    scrubbing: bool,
    has_error: bool,
    in_pip: bool,
    downloading: bool,
    pending_seek: bool,
}

impl SkipGate {
    fn allows_overlay(self) -> bool {
        !self.access_limited
            && self.surface == PlayerSurface::None
            && !self.scrubbing
            && !self.has_error
            && !self.tool_focused
            && !self.in_pip
            && !self.downloading
            && !self.pending_seek
            && (!self.is_tv || self.fullscreen)
    }

    fn allows_confirm_skip(self) -> bool {
        self.is_tv && self.allows_overlay()
    }
}

fn manual_candidate(
    run: &SegmentRun,
    clips: &Clips,
    prefs: &Preferences,
    position: f64,
    duration: f64,
) -> Option<Manual> {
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
}

fn skip_button_label(ctx: crate::policy::UiContext, title: &str) -> String {
    if ctx.is_tv() {
        format!("按确认  {title}")
    } else if ctx.shows_focus_ring() {
        format!("↑  {title}")
    } else {
        title.to_owned()
    }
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
            write: Task::new(),
            prompt_timer: Task::new(),
            prompt_active: stored(None),
            prompt_dismissed: signal(None),
            prompt_generation: signal(0),
            revision: signal(0),
            muted: signal(false),
            targets: stored((0, Vec::new())),
            mode: signal(PanelMode::List),
            draft_category: signal(Category::Sponsor),
            draft_action: signal(Action::Skip),
            draft_start: signal("00:00".to_owned()),
            draft_end: signal("00:00".to_owned()),
            busy: signal(false),
            feedback: signal(None),
            preview: stored(None),
            previewing: signal(false),
        }
    }

    pub(super) fn reset(self, changed: bool) {
        self.request.cancel();
        self.clear_prompt();
        self.targets.replace((0, Vec::new()));
        self.clear_preview();
        if changed {
            self.write.cancel();
            self.busy.set(false);
            self.mode.set(PanelMode::List);
            self.feedback.set(None);
            self.run.replace(SegmentRun::default());
        } else {
            self.run.with(|run| run.set_muted(false));
        }
        self.muted.set(false);
    }

    pub(super) fn release(self) {
        self.clear_prompt();
        self.clear_preview();
        self.run.with(|run| run.clear_mutes());
        self.set_muted(false);
    }

    pub(super) fn seek_started(self) {
        self.clear_prompt();
        self.run.with(|run| run.seek_started());
        self.set_muted(false);
    }

    fn clear_prompt(self) {
        self.prompt_timer.cancel();
        self.prompt_active.replace(None);
        self.prompt_dismissed.set(None);
        self.prompt_generation.update(|n| *n = n.wrapping_add(1));
    }

    fn clear_preview(self) -> bool {
        let was = self.preview.replace(None).is_some();
        self.previewing.set(false);
        was
    }

    fn set_muted(self, muted: bool) {
        if self.run.with(|run| run.set_muted(muted)) {
            self.muted.set(muted);
        }
    }

    fn draft_snapshot(self) -> Draft {
        Draft {
            category: self.draft_category.get_untracked(),
            action: self.draft_action.get_untracked(),
            start: self.draft_start.get_untracked(),
            end: self.draft_end.get_untracked(),
        }
    }

    fn apply_draft(self, draft: Draft) {
        self.draft_category.set(draft.category);
        self.draft_action.set(draft.action);
        self.draft_start.set(draft.start);
        self.draft_end.set(draft.end);
    }

    fn manual(self, clips: &Clips, position: f64, duration: f64) -> Option<Manual> {
        self.prefs.with(|prefs| {
            self.run
                .with(|run| manual_candidate(run, clips, prefs, position, duration))
        })
    }
}

fn supports_community_submission(ctx: crate::policy::UiContext, enabled: bool) -> bool {
    !ctx.is_tv() && enabled
}

impl Player {
    fn community_target(self) -> Option<nsh_client::sponsor::Target> {
        let detail = self.detail.get();
        self.with_catalog(|session| session?.community_target(&detail))
    }

    fn community_enabled(self) -> bool {
        self.credits.prefs.with(|p| p.enabled) && self.community_target().is_some()
    }

    fn can_submit_community(self) -> bool {
        supports_community_submission(self.shell.policy_untracked(), self.community_enabled())
    }

    pub(super) fn load_community(self) {
        self.fetch_community(false);
    }

    fn refresh_community(self) {
        self.fetch_community(true);
    }

    fn fetch_community(self, refresh: bool) {
        if !self.credits.prefs.with(|p| p.enabled) {
            return;
        }
        let Some(target) = self.community_target() else {
            return;
        };
        let client = self.shell.client.get();
        self.credits.request.start(async move {
            let response = if refresh {
                client.refresh_community_segments(target.clone()).await
            } else {
                client.community_segments(target.clone()).await
            };
            let clips = match response {
                Ok(segments) => segments,
                Err(error) => {
                    log::warn!("community segments unavailable ({})", error.diagnostic());
                    if refresh {
                        self.credits
                            .feedback
                            .set(Some(PanelFeedback::Error(describe_sponsor_error(&error))));
                    }
                    return;
                }
            };
            if !refresh && clips.is_empty() {
                return;
            }
            let attached = self.with_catalog_mut(|session| {
                session.is_some_and(|s| s.set_community(&self.detail.get(), &target, clips))
            });
            if attached {
                self.credits.revision.update(|r| *r += 1);
                self.check_credits();
            }
        });
    }

    fn step_preview(self) -> bool {
        if self.credits.preview.with(|p| p.is_none()) {
            return false;
        }
        let step = self.with_native_untracked(|s| {
            let s = s?;
            if !s.is_ready() || !s.output_ready() || !s.foreground || s.is_released() {
                return None;
            }
            if !s.playing {
                return None;
            }
            let position = s.position_ms as f64 / 1000.;
            self.credits
                .preview
                .with(|preview| preview.as_mut().map(|p| p.tick(position, s.is_ended())))
        });
        match step {
            Some(PreviewStep::Seek(target)) => self.seek_to(target),
            Some(PreviewStep::Mute(muted)) => self.credits.set_muted(muted),
            Some(PreviewStep::Stop) => self.finish_preview(Some("预览结束")),
            Some(PreviewStep::None) | None => {}
        }
        true
    }

    fn finish_preview(self, notice: Option<&'static str>) {
        if self.credits.clear_preview() {
            self.credits.set_muted(false);
            self.command("pause", Value::Null);
            if let Some(text) = notice {
                self.credits
                    .feedback
                    .set(Some(PanelFeedback::Notice(text.into())));
            }
        }
    }

    fn cancel_preview(self) {
        self.finish_preview(None);
    }

    fn close_markers_panel(self) {
        self.cancel_preview();
        dismiss_keyboard();
    }

    pub(super) fn check_credits(self) {
        if self
            .session
            .with_untracked(SessionState::pending_seek)
            .is_some()
            || self.scrub.with_untracked(Option::is_some)
            || self.has_error_untracked()
            || self.downloading.get_untracked()
            || self.access.get_untracked().is_limited()
            || self.shell.in_pip.get_untracked()
            || untracked(lifecycle) == Lifecycle::Background
        {
            self.credits.set_muted(false);
            return;
        }
        if self.step_preview() {
            return;
        }
        if self.selecting() {
            self.credits.set_muted(false);
            return;
        }
        let result = self.with_catalog(|session| {
            let clips = session?.segments();
            if clips.pgc.is_empty() && clips.community.is_empty() {
                return None;
            }
            self.with_native_untracked(|s| {
                let s = s?;
                if !s.is_ready()
                    || !s.output_ready()
                    || !s.foreground
                    || s.is_released()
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

    fn skip_gate(self) -> SkipGate {
        SkipGate {
            is_tv: self.shell.policy().is_tv(),
            fullscreen: self.is_fullscreen(),
            surface: self.surface.get(),
            tool_focused: self.tool.get().is_some(),
            access_limited: self.access.get().is_limited(),
            scrubbing: self.scrub.with(Option::is_some),
            has_error: self.has_error(),
            in_pip: self.shell.in_pip.get(),
            downloading: self.downloading.get(),
            pending_seek: self.session.with(SessionState::pending_seek).is_some(),
        }
    }

    fn raw_active_skip(self) -> Option<Manual> {
        if !self.skip_gate().allows_overlay() {
            return None;
        }
        let (position, duration) = self.with_native(|s| {
            let s = s?;
            (s.output_ready() && !s.is_released() && s.is_ready())
                .then_some((s.position_ms as f64 / 1000., s.duration_ms as f64 / 1000.))
        })?;
        self.credits.revision.get();
        self.credits.muted.get();
        self.with_catalog(|session| self.credits.manual(session?.segments(), position, duration))
    }

    fn active_skip(self) -> Option<Manual> {
        let manual = self.raw_active_skip()?;
        (self.credits.prompt_dismissed.get() != Some(manual.behavior)).then_some(manual)
    }

    pub(super) fn timeline_markers(self) -> impl IntoElement {
        let media = computed(move || {
            self.with_native(|s| {
                let s = s?;
                (s.output_ready() && !s.is_released() && s.duration_ms > 0)
                    .then_some((s.id, s.duration_ms))
            })
        });
        dynamic(move || {
            let (_, duration) = media.get()?;
            self.credits.revision.get();
            let duration = duration as f64 / 1000.;
            let segments = self.with_catalog(|session| {
                let clips = session?.segments();
                self.credits.prefs.with(|prefs| {
                    let mut marks = clips
                        .visible(prefs, duration)
                        .take(96)
                        .filter_map(|(clip, behavior, _)| {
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
                            Some(
                                ui_nsh_widgets::player::timeline::Span::new(
                                    start, end, duration, 0.003,
                                )?
                                .view(rgb(color))
                                .test_id(id),
                            )
                        })
                        .peekable();
                    marks.peek()?;
                    Some(
                        view()
                            .absolute()
                            .bottom_0()
                            .w_full()
                            .h(px(2.))
                            .children(marks),
                    )
                })
            });
            ui_nsh_widgets::player::timeline::marker_strip(segments, self.chapter_ticks(duration))
        })
    }

    pub(super) fn has_markers(self) -> bool {
        if self.can_submit_community() {
            return true;
        }
        let duration = self.duration_ms_untracked() as f64 / 1000.;
        self.with_catalog(|session| {
            session.is_some_and(|s| {
                self.credits
                    .prefs
                    .with(|p| s.segments().visible(p, duration).next().is_some())
            })
        })
    }

    fn marker_items(self) -> (i64, Vec<MarkerItem>) {
        let (id, duration) = self
            .with_native_untracked(|s| s.map_or((0, 0.), |s| (s.id, s.duration_ms as f64 / 1000.)));
        let mut items: Vec<MarkerItem> = self.with_catalog(|session| {
            let Some(session) = session else {
                return Vec::new();
            };
            self.credits.prefs.with(|prefs| {
                session
                    .segments()
                    .visible(prefs, duration)
                    .take(96)
                    .map(|(clip, behavior, policy)| {
                        let [start, _] = behavior.times(duration);
                        let (color, description, community) = match clip {
                            Segment::Pgc(_) => (0x47d4be, None, None),
                            Segment::Community(segment) => (
                                ui_model::design::theme::segment_color(segment.spec.category()),
                                segment.description.clone(),
                                segment
                                    .uuid
                                    .as_ref()
                                    .map(|uuid| (uuid.clone(), segment.spec.category())),
                            ),
                        };
                        MarkerItem {
                            start,
                            time: describe_time(behavior, duration),
                            label: short_label(clip),
                            action_label: policy.action_label(behavior.action()),
                            color,
                            behavior,
                            description,
                            community,
                        }
                    })
                    .collect()
            })
        });
        items.sort_by(|a, b| a.start.total_cmp(&b.start));
        (id, items)
    }

    pub(super) fn marker_labels(self) -> Vec<String> {
        self.credits.mode.set(PanelMode::List);
        self.credits.feedback.set(None);
        let (id, items) = self.marker_items();
        let (starts, mut labels): (Vec<f64>, Vec<String>) = items
            .into_iter()
            .map(|item| {
                (
                    item.start,
                    format!("{}  {} · {}", item.time, item.label, item.action_label),
                )
            })
            .unzip();
        self.credits.targets.replace((id, starts));
        if labels.is_empty() && self.can_submit_community() {
            labels.push("标记并提交片段".to_owned());
        }
        labels
    }

    pub(super) fn choose_marker(self, index: usize) {
        let (id, starts) = self.credits.targets.replace((0, Vec::new()));
        if Some(id) == self.session_id()
            && let Some(&seconds) = starts.get(index)
        {
            self.seek_to(seconds);
        }
    }

    pub(super) fn skip_credits_on_confirm(self) -> bool {
        untracked(move || self.skip_gate().allows_confirm_skip()) && self.skip_credits()
    }

    fn current_mark_position(self) -> f64 {
        let duration = self.duration_ms_untracked() as f64 / 1000.;
        let ms = self.confirmed().unwrap_or_else(|| self.position());
        let seconds = ms as f64 / 1000.;
        if duration > 0. {
            seconds.clamp(0., duration)
        } else {
            seconds.max(0.)
        }
    }

    fn open_editor(self) {
        self.cancel_preview();
        self.credits.feedback.set(None);
        self.credits
            .apply_draft(Draft::at(self.current_mark_position()));
        self.credits.mode.set(PanelMode::Editor);
    }

    fn toggle_preview(self) {
        if self.credits.previewing.get_untracked() {
            self.cancel_preview();
            return;
        }
        let duration = self.duration_ms_untracked() as f64 / 1000.;
        let draft = self.credits.draft_snapshot();
        let spec = match draft.validate(duration) {
            Ok(spec) => spec,
            Err(reason) => {
                self.credits
                    .feedback
                    .set(Some(PanelFeedback::Error(reason.into())));
                return;
            }
        };
        let Some(preview) = Preview::from_spec(spec, duration) else {
            self.credits
                .feedback
                .set(Some(PanelFeedback::Error("当前无法预览该片段。".into())));
            return;
        };
        self.credits.set_muted(false);
        self.credits.preview.replace(Some(preview));
        self.credits.previewing.set(true);
        self.credits
            .feedback
            .set(Some(PanelFeedback::Notice(preview.notice())));
        self.seek_to(preview.start_position());
        self.command("play", Value::Null);
    }

    fn submit_draft(self) {
        if self.credits.busy.get_untracked() {
            return;
        }
        self.cancel_preview();
        let duration = self.duration_ms_untracked() as f64 / 1000.;
        let draft = self.credits.draft_snapshot();
        let spec = match draft.validate(duration) {
            Ok(spec) => spec,
            Err(reason) => {
                self.credits
                    .feedback
                    .set(Some(PanelFeedback::Error(reason.into())));
                return;
            }
        };
        let Some(target) = self.community_target() else {
            self.credits.feedback.set(Some(PanelFeedback::Error(
                "当前视频不支持提交社区片段。".into(),
            )));
            return;
        };
        let client = self.shell.client.get();
        self.credits.busy.set(true);
        self.credits
            .feedback
            .set(Some(PanelFeedback::Notice("正在提交片段…".into())));
        self.credits.write.start(async move {
            let result = client.submit_segments(target, duration, vec![spec]).await;
            self.credits.busy.set(false);
            self.shell.preferences.set(client.preferences());
            match result {
                Ok(()) => {
                    self.credits.mode.set(PanelMode::List);
                    self.credits
                        .feedback
                        .set(Some(PanelFeedback::Notice("已提交片段".into())));
                    self.refresh_community();
                }
                Err(error) => {
                    self.credits
                        .feedback
                        .set(Some(PanelFeedback::Error(describe_sponsor_error(&error))));
                }
            }
        });
    }

    fn vote_community_segment(self, uuid: String, vote: Vote, success: String) {
        if self.credits.busy.get_untracked() {
            return;
        }
        let client = self.shell.client.get();
        self.credits.busy.set(true);
        self.credits
            .feedback
            .set(Some(PanelFeedback::Notice("正在提交反馈…".into())));
        self.credits.write.start(async move {
            let result = client.vote_segment(uuid, vote).await;
            self.credits.busy.set(false);
            self.shell.preferences.set(client.preferences());
            match result {
                Ok(()) => {
                    self.credits.mode.set(PanelMode::List);
                    self.credits
                        .feedback
                        .set(Some(PanelFeedback::Notice(success)));
                    self.refresh_community();
                }
                Err(error) => {
                    self.credits
                        .feedback
                        .set(Some(PanelFeedback::Error(describe_sponsor_error(&error))));
                }
            }
        });
    }

    pub(super) fn markers_panel(self) -> Option<View> {
        if self.shell.tv {
            return None;
        }
        let ctx = self.shell.ui_ctx;
        let has_parent = self.menu_parent_untracked().is_some();
        let mut config = SheetConfig::new("player-markers", Menu::Markers.title()).translucent();
        config.alongside_video = true;
        if has_parent {
            config = config.with_back();
        }
        let dismiss = move || {
            self.shell.note_touch_input();
            if self.credits.mode.get_untracked() != PanelMode::List {
                self.cancel_preview();
                dismiss_keyboard();
                self.credits.mode.set(PanelMode::List);
                self.credits.feedback.set(None);
            } else {
                self.menu_back(Menu::Markers);
            }
        };
        let body = view()
            .flex_1()
            .min_h_0()
            .flex_col()
            .p(px(tokens::space::MD))
            .gap(px(tokens::space::SM))
            .child(self.markers_status_banner())
            .child(dynamic(move || match self.credits.mode.get() {
                PanelMode::List => self.markers_list_view().into_element(),
                PanelMode::Editor => self.markers_editor_view().into_element(),
                PanelMode::CategoryPicker {
                    uuid,
                    current,
                    action,
                    summary,
                } => self
                    .markers_category_picker(uuid, current, action, summary)
                    .into_element(),
            }));
        cleanup(move || self.close_markers_panel());
        Some(adaptive_sheet(ctx, config, dismiss, body))
    }

    fn markers_status_banner(self) -> impl IntoElement {
        dynamic(move || {
            let feedback = self.credits.feedback.get()?;
            let (message, is_error) = match feedback {
                PanelFeedback::Notice(text) => (text, false),
                PanelFeedback::Error(text) => (text, true),
            };
            Some(
                view()
                    .test_id("sponsor-panel-status")
                    .flex_none()
                    .w_full()
                    .px(px(tokens::space::SM + 2.))
                    .py(px(tokens::space::XS + 2.))
                    .rounded(px(tokens::radius::SM))
                    .bg(if is_error {
                        tokens::status::DANGER_TINT
                    } else {
                        tokens::status::INFO_TINT
                    })
                    .child(text(message).text_size(px(12.5)).text_color(if is_error {
                        tokens::status::DANGER
                    } else {
                        tokens::INK
                    })),
            )
        })
    }

    fn markers_list_view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let community_enabled = self.community_enabled();
        let can_submit = self.can_submit_community();
        let (_, items) = {
            self.credits.revision.get();
            self.marker_items()
        };
        let count_text = if items.is_empty() {
            "当前分 P 暂无标记片段".to_owned()
        } else {
            format!("{} 个片段", items.len())
        };
        let header = view()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .child(
                text(count_text)
                    .text_size(px(13.))
                    .text_color(tokens::MUTED),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .children(community_enabled.then(|| {
                        button(
                            ctx,
                            None,
                            "刷新",
                            ButtonVariant::Ghost,
                            || false,
                            || false,
                            move || !self.credits.busy.get(),
                            move || {
                                self.shell.note_touch_input();
                                self.refresh_community();
                            },
                        )
                        .h(px(30.))
                        .test_id("sponsor-refresh")
                    }))
                    .children(can_submit.then(|| {
                        button(
                            ctx,
                            None,
                            "标记并提交",
                            ButtonVariant::Primary,
                            || false,
                            || false,
                            move || !self.credits.busy.get(),
                            move || {
                                self.shell.note_touch_input();
                                self.open_editor();
                            },
                        )
                        .h(px(30.))
                        .test_id("sponsor-open-editor")
                    })),
            );
        let rows = scroll().flex_1().min_h_0().child(
            view()
                .w_full()
                .flex_col()
                .gap(px(tokens::space::SM))
                .children(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| self.marker_row(index, item)),
                ),
        );
        view()
            .flex_1()
            .min_h_0()
            .flex_col()
            .gap(px(tokens::space::SM))
            .child(header)
            .child(rows)
    }

    fn marker_row(self, index: usize, item: MarkerItem) -> View {
        let ctx = self.shell.ui_ctx;
        let summary = format!("{} · {}", item.time, item.label);
        let locate = (item.behavior != Behavior::Full).then(|| {
            let start = item.start;
            let label = if matches!(item.behavior, Behavior::Poi(_)) {
                "跳到时刻"
            } else {
                "定位"
            };
            button(
                ctx,
                None,
                label,
                ButtonVariant::Ghost,
                || false,
                || false,
                || true,
                move || {
                    self.shell.note_touch_input();
                    self.seek_to(start);
                },
            )
            .h(px(30.))
            .test_id(&format!("sponsor-locate-{index}"))
        });
        let votes = item.community.map(|(uuid, category)| {
            let action = item.behavior.action();
            let has_alternatives = !compatible_categories(category, action).is_empty();
            let up_uuid = uuid.clone();
            let down_uuid = uuid.clone();
            let pick_uuid = uuid;
            let pick_summary = summary.clone();
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(tokens::space::XS))
                .child(
                    button(
                        ctx,
                        None,
                        "赞成",
                        ButtonVariant::Outlined,
                        || false,
                        || false,
                        move || !self.credits.busy.get(),
                        move || {
                            self.shell.note_touch_input();
                            self.vote_community_segment(
                                up_uuid.clone(),
                                Vote::Up,
                                "已赞成该片段".into(),
                            );
                        },
                    )
                    .h(px(30.))
                    .test_id(&format!("sponsor-vote-up-{index}")),
                )
                .child(
                    button(
                        ctx,
                        None,
                        "反对",
                        ButtonVariant::Outlined,
                        || false,
                        || false,
                        move || !self.credits.busy.get(),
                        move || {
                            self.shell.note_touch_input();
                            self.vote_community_segment(
                                down_uuid.clone(),
                                Vote::Down,
                                "已反对该片段".into(),
                            );
                        },
                    )
                    .h(px(30.))
                    .test_id(&format!("sponsor-vote-down-{index}")),
                )
                .children(has_alternatives.then(|| {
                    button(
                        ctx,
                        None,
                        "改类",
                        ButtonVariant::Outlined,
                        || false,
                        || false,
                        move || !self.credits.busy.get(),
                        move || {
                            self.shell.note_touch_input();
                            self.credits.feedback.set(None);
                            self.credits.mode.set(PanelMode::CategoryPicker {
                                uuid: pick_uuid.clone(),
                                current: category,
                                action,
                                summary: pick_summary.clone(),
                            });
                        },
                    )
                    .h(px(30.))
                    .test_id(&format!("sponsor-vote-category-{index}"))
                }))
        });
        view()
            .test_id(&format!("sponsor-marker-{index}"))
            .w_full()
            .p(px(tokens::space::SM + 2.))
            .rounded(px(tokens::radius::MD))
            .bg(tokens::SURFACE)
            .border_1()
            .border_color(tokens::hairline)
            .flex_col()
            .gap(px(tokens::space::XS + 2.))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::SM))
                    .child(
                        view()
                            .size(px(8.))
                            .flex_none()
                            .rounded(px(4.))
                            .bg(rgb(item.color)),
                    )
                    .child(
                        text(format!(
                            "{}  {} · {}",
                            item.time, item.label, item.action_label
                        ))
                        .flex_1()
                        .text_size(px(13.5))
                        .text_color(tokens::INK),
                    ),
            )
            .children(
                item.description
                    .map(|desc| text(desc).text_size(px(12.)).text_color(tokens::MUTED)),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .children(locate)
                    .children(votes),
            )
    }

    fn markers_category_picker(
        self,
        uuid: String,
        current: Category,
        action: Action,
        summary: String,
    ) -> View {
        let ctx = self.shell.ui_ctx;
        let choices = compatible_categories(current, action);
        let header = view()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .child(
                view()
                    .flex_1()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        text("更改片段类别")
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens::INK),
                    )
                    .child(text(summary).text_size(px(12.)).text_color(tokens::MUTED)),
            )
            .child(
                button(
                    ctx,
                    None,
                    "返回",
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    move || !self.credits.busy.get(),
                    move || {
                        self.shell.note_touch_input();
                        self.credits.mode.set(PanelMode::List);
                    },
                )
                .h(px(30.))
                .test_id("sponsor-category-back"),
            );
        let list_body = scroll().flex_1().min_h_0().child(
            view()
                .w_full()
                .flex_col()
                .gap(px(tokens::space::XS))
                .children(choices.into_iter().enumerate().map(|(index, target)| {
                    let vote_uuid = uuid.clone();
                    let label_text = target.label();
                    view()
                        .test_id(&format!("sponsor-category-choice-{index}"))
                        .role(AccessibilityRole::Button)
                        .label(label_text)
                        .w_full()
                        .min_h(px(38.))
                        .px(px(tokens::space::SM + 2.))
                        .py(px(tokens::space::XS + 2.))
                        .rounded(px(tokens::radius::SM))
                        .bg(tokens::SURFACE)
                        .border_1()
                        .border_color(tokens::hairline)
                        .flex_row()
                        .items_center()
                        .gap(px(tokens::space::SM))
                        .disabled(move || self.credits.busy.get())
                        .on_press(move || {
                            self.shell.note_touch_input();
                            self.vote_community_segment(
                                vote_uuid.clone(),
                                Vote::Category(target),
                                format!("已提交类别修正：{}", target.label()),
                            );
                        })
                        .child(
                            view()
                                .size(px(8.))
                                .flex_none()
                                .rounded(px(4.))
                                .bg(rgb(ui_model::design::theme::segment_color(target))),
                        )
                        .child(text(label_text).text_size(px(13.5)).text_color(tokens::INK))
                })),
        );
        view()
            .flex_1()
            .min_h_0()
            .flex_col()
            .gap(px(tokens::space::SM))
            .child(header)
            .child(list_body)
    }

    fn markers_editor_view(self) -> View {
        let ctx = self.shell.ui_ctx;
        let credits = self.credits;
        let header = view()
            .flex_none()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(tokens::space::SM))
            .child(
                text("标记并提交片段")
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens::INK),
            )
            .child(
                button(
                    ctx,
                    None,
                    "返回列表",
                    ButtonVariant::Ghost,
                    || false,
                    || false,
                    move || !credits.busy.get(),
                    move || {
                        self.shell.note_touch_input();
                        self.cancel_preview();
                        dismiss_keyboard();
                        credits.feedback.set(None);
                        credits.mode.set(PanelMode::List);
                    },
                )
                .h(px(30.))
                .test_id("sponsor-editor-back"),
            );

        let categories = view()
            .flex_col()
            .gap(px(tokens::space::XS))
            .child(
                text("片段类别")
                    .text_size(px(12.5))
                    .text_color(tokens::MUTED),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(tokens::space::XS))
                    .children(Category::ALL.into_iter().enumerate().map(|(index, cat)| {
                        view()
                            .test_id(&format!("sponsor-draft-category-{index}"))
                            .role(AccessibilityRole::Button)
                            .label(cat.label())
                            .h(px(30.))
                            .px(px(tokens::space::SM))
                            .rounded(px(tokens::radius::SM))
                            .border_1()
                            .border_color(move || {
                                if credits.draft_category.get() == cat {
                                    tokens::ACCENT.rgba()
                                } else {
                                    tokens::hairline()
                                }
                            })
                            .bg(move || {
                                if credits.draft_category.get() == cat {
                                    tokens::active_fill_rgba()
                                } else {
                                    tokens::SURFACE.rgba()
                                }
                            })
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .disabled(move || credits.busy.get())
                            .on_press(move || {
                                self.shell.note_touch_input();
                                self.cancel_preview();
                                let mut draft = credits.draft_snapshot();
                                draft.set_category(cat);
                                credits.apply_draft(draft);
                                credits.feedback.set(None);
                            })
                            .child(
                                view()
                                    .size(px(7.))
                                    .rounded(px(3.5))
                                    .bg(rgb(ui_model::design::theme::segment_color(cat))),
                            )
                            .child(
                                text(cat.label())
                                    .text_size(px(12.5))
                                    .text_color(tokens::INK),
                            )
                    })),
            );

        let actions = view()
            .flex_col()
            .gap(px(tokens::space::XS))
            .child(
                text("处理方式")
                    .text_size(px(12.5))
                    .text_color(tokens::MUTED),
            )
            .child(dynamic(move || {
                let category = credits.draft_category.get();
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(tokens::space::XS))
                    .children(category.actions().iter().copied().enumerate().map(
                        |(index, action)| {
                            button(
                                ctx,
                                None,
                                action.label(),
                                if credits.draft_action.get() == action {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outlined
                                },
                                || false,
                                move || credits.draft_action.get() == action,
                                move || !credits.busy.get(),
                                move || {
                                    self.shell.note_touch_input();
                                    self.cancel_preview();
                                    let mut draft = credits.draft_snapshot();
                                    draft.set_action(action);
                                    credits.apply_draft(draft);
                                    credits.feedback.set(None);
                                },
                            )
                            .h(px(30.))
                            .test_id(&format!("sponsor-draft-action-{index}"))
                        },
                    ))
            }));

        let timestamps = view()
            .flex_col()
            .gap(px(tokens::space::SM))
            .child(dynamic(move || {
                let action = credits.draft_action.get();
                if action == Action::Full {
                    let duration = self.duration_ms() as f64 / 1000.;
                    return view()
                        .p(px(tokens::space::SM))
                        .rounded(px(tokens::radius::SM))
                        .bg(tokens::SURFACE)
                        .child(
                            text(format!("整段标记：00:00 – {}", format_time(duration)))
                                .text_size(px(12.5))
                                .text_color(tokens::MUTED),
                        );
                }
                let start_label = if action == Action::Poi {
                    "精彩时刻时间"
                } else {
                    "开始时间"
                };
                let mut group = view()
                    .flex_col()
                    .gap(px(tokens::space::SM))
                    .child(self.timestamp_editor(true, start_label));
                if matches!(action, Action::Skip | Action::Mute) {
                    group = group.child(self.timestamp_editor(false, "结束时间"));
                }
                group
            }));

        let footer = view()
            .flex_none()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(tokens::space::SM))
            .child(
                button(
                    ctx,
                    None,
                    move || {
                        if credits.previewing.get() {
                            "停止预览"
                        } else {
                            "预览片段"
                        }
                    },
                    ButtonVariant::Outlined,
                    || false,
                    move || credits.previewing.get(),
                    move || !credits.busy.get(),
                    move || {
                        self.shell.note_touch_input();
                        self.toggle_preview();
                    },
                )
                .flex_1()
                .h(px(36.))
                .test_id("sponsor-preview-toggle"),
            )
            .child(
                button(
                    ctx,
                    None,
                    move || {
                        if credits.busy.get() {
                            "提交中…"
                        } else {
                            "提交片段"
                        }
                    },
                    ButtonVariant::Primary,
                    || false,
                    || false,
                    move || !credits.busy.get(),
                    move || {
                        self.shell.note_touch_input();
                        self.submit_draft();
                    },
                )
                .flex_1()
                .h(px(36.))
                .test_id("sponsor-submit"),
            );

        view()
            .flex_1()
            .min_h_0()
            .flex_col()
            .gap(px(tokens::space::SM))
            .child(header)
            .child(
                scroll().flex_1().min_h_0().child(
                    view()
                        .w_full()
                        .flex_col()
                        .gap(px(tokens::space::MD))
                        .child(categories)
                        .child(actions)
                        .child(timestamps),
                ),
            )
            .child(footer)
    }

    fn timestamp_editor(self, is_start: bool, title: &'static str) -> View {
        let ctx = self.shell.ui_ctx;
        let credits = self.credits;
        let signal = if is_start {
            credits.draft_start
        } else {
            credits.draft_end
        };
        let input_id = if is_start {
            "sponsor-draft-start"
        } else {
            "sponsor-draft-end"
        };
        let mark_id = if is_start {
            "sponsor-mark-start"
        } else {
            "sponsor-mark-end"
        };
        let prefix = if is_start { "start" } else { "end" };
        let edge_label = if is_start { "开头" } else { "结尾" };
        let edge_id = if is_start {
            "sponsor-start-zero"
        } else {
            "sponsor-end-max"
        };

        let nudge = move |delta: f64| {
            self.shell.note_touch_input();
            self.cancel_preview();
            let duration = self.duration_ms_untracked() as f64 / 1000.;
            let mut draft = credits.draft_snapshot();
            if is_start {
                draft.adjust_start(delta, duration);
            } else {
                draft.adjust_end(delta, duration);
            }
            credits.apply_draft(draft);
            credits.feedback.set(None);
        };

        view()
            .flex_col()
            .gap(px(tokens::space::XS))
            .child(text(title).text_size(px(12.5)).text_color(tokens::MUTED))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .child(
                        nsh_core::element::input()
                            .test_id(input_id)
                            .flex_1()
                            .h(px(34.))
                            .px(px(tokens::space::SM))
                            .rounded(px(tokens::radius::SM))
                            .bg(tokens::INPUT)
                            .border_1()
                            .border_color(tokens::hairline)
                            .text_size(px(13.5))
                            .text_color(tokens::INK)
                            .placeholder("秒或 分:秒")
                            .placeholder_color(Hsla::from(tokens::MUTED.rgba()))
                            .max_length(16)
                            .value(move || signal.get())
                            .on_change(move |value: &str| {
                                self.cancel_preview();
                                signal.set(value.to_owned());
                                credits.feedback.set(None);
                            }),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            "当前位置",
                            ButtonVariant::Outlined,
                            || false,
                            || false,
                            move || !credits.busy.get(),
                            move || {
                                self.shell.note_touch_input();
                                self.cancel_preview();
                                let position = self.current_mark_position();
                                let mut draft = credits.draft_snapshot();
                                if is_start {
                                    draft.mark_start(position);
                                } else {
                                    draft.mark_end(position);
                                }
                                credits.apply_draft(draft);
                                credits.feedback.set(None);
                            },
                        )
                        .h(px(34.))
                        .test_id(mark_id),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(tokens::space::XS))
                    .children(
                        [
                            ("-1s", -1.0, "minus-1"),
                            ("-0.5s", -0.5, "minus-half"),
                            ("+0.5s", 0.5, "plus-half"),
                            ("+1s", 1.0, "plus-1"),
                        ]
                        .map(|(text_label, delta, suffix)| {
                            button(
                                ctx,
                                None,
                                text_label,
                                ButtonVariant::Ghost,
                                || false,
                                || false,
                                move || !credits.busy.get(),
                                move || nudge(delta),
                            )
                            .h(px(28.))
                            .test_id(&format!("sponsor-{prefix}-{suffix}"))
                        }),
                    )
                    .child(
                        button(
                            ctx,
                            None,
                            edge_label,
                            ButtonVariant::Ghost,
                            || false,
                            || false,
                            move || !credits.busy.get(),
                            move || {
                                self.shell.note_touch_input();
                                self.cancel_preview();
                                let target = if is_start {
                                    0.
                                } else {
                                    self.duration_ms_untracked() as f64 / 1000.
                                };
                                let mut draft = credits.draft_snapshot();
                                if is_start {
                                    draft.mark_start(target);
                                } else {
                                    draft.mark_end(target);
                                }
                                credits.apply_draft(draft);
                                credits.feedback.set(None);
                            },
                        )
                        .h(px(28.))
                        .test_id(edge_id),
                    ),
            )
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
        let raw_active = computed(move || self.raw_active_skip());
        let active = computed(move || {
            let manual = raw_active.get()?;
            (self.credits.prompt_dismissed.get() != Some(manual.behavior)).then_some(manual)
        });
        cleanup(move || self.credits.prompt_timer.cancel());
        effect(move || {
            self.credits.prompt_generation.get();
            let current = raw_active.get().map(|m| m.behavior);
            let dismissed = self.credits.prompt_dismissed.get_untracked();
            if dismissed.is_some() && current != dismissed {
                self.credits.prompt_dismissed.set(None);
            }
            if current == self.credits.prompt_active.get() {
                return;
            }
            self.credits.prompt_timer.cancel();
            self.credits.prompt_active.replace(current);
            if let Some(behavior) = current {
                self.credits.prompt_timer.start(async move {
                    timer(SKIP_PROMPT_DURATION).await;
                    if self.credits.prompt_active.get() == Some(behavior) {
                        self.credits.prompt_dismissed.set(Some(behavior));
                    }
                });
            }
        });
        dynamic(move || {
            let segment = active.get()?;
            let title = format!("{}{}", segment.behavior.action().label(), segment.label);
            let tv = self.shell.tv;
            let button = if tv {
                view()
                    .absolute()
                    .role(AccessibilityRole::Button)
                    .bottom(move || {
                        let base = if self.is_fullscreen() {
                            ctx.get().playback_hud_insets().bottom
                        } else {
                            0.
                        };
                        px(base + if self.chrome.is_visible() { 96. } else { 22. })
                    })
                    .rounded(px(tokens::radius::MD))
                    .border(move || px(kit::focus::focus_border_width(ctx.get())))
                    .border_color(tokens::FOCUS_RING)
                    .bg(rgb(tokens::player::SCRIM).opacity(tokens::player::DRAWER_ALPHA))
                    .px(px(tokens::space::MD + 2.))
                    .h(move || {
                        px(tokens::ControlScale::for_distance(ctx.get().distance).pill_height)
                    })
                    .justify_center()
            } else {
                self.touch_prompt()
                    .min_w(px(tokens::MIN_TOUCH_TARGET))
                    .max_w(relative(0.4))
                    .items_center()
            };
            Some(
                button
                    .test_id("skip-credits")
                    .right(move || {
                        px(if self.is_fullscreen() {
                            ctx.get().playback_hud_insets().right
                        } else if tv {
                            tokens::space::LG
                        } else {
                            tokens::space::MD
                        })
                    })
                    .label(title.clone())
                    .on_press(move || {
                        self.skip_credits();
                    })
                    .child(
                        text(move || skip_button_label(ctx.get(), &title))
                            .text_size(move || {
                                px(tokens::TypeScale::for_distance(ctx.get().distance).label)
                            })
                            .text_color(rgb(tokens::player::INK))
                            .when(!tv, tokens::overlay_text)
                            .number_of_lines(1),
                    ),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{DeviceKind, InputMode, Inset, UiContext};
    use app_core::segments::{
        Action, Category, CommunitySegment, Interval, PgcSegment, Policy, SegmentSpec,
    };

    fn tv_fullscreen_gate() -> SkipGate {
        SkipGate {
            is_tv: true,
            fullscreen: true,
            surface: PlayerSurface::None,
            tool_focused: false,
            access_limited: false,
            scrubbing: false,
            has_error: false,
            in_pip: false,
            downloading: false,
            pending_seek: false,
        }
    }

    fn policy_ctx(device: DeviceKind, input: InputMode, width: f32, height: f32) -> UiContext {
        UiContext::from_metrics(
            device,
            input,
            Size {
                width: px(width),
                height: px(height),
            },
            Inset::ZERO,
            Some(height),
        )
    }

    #[test]
    fn confirm_skip_gate_allows_only_unobstructed_tv_fullscreen() {
        let base = tv_fullscreen_gate();
        assert!(base.allows_overlay());
        assert!(base.allows_confirm_skip());

        let tv_inline = SkipGate {
            fullscreen: false,
            ..base
        };
        assert!(!tv_inline.allows_overlay());
        assert!(!tv_inline.allows_confirm_skip());

        let tablet_full = SkipGate {
            is_tv: false,
            fullscreen: true,
            ..base
        };
        assert!(tablet_full.allows_overlay());
        assert!(!tablet_full.allows_confirm_skip());

        let tablet_inline = SkipGate {
            is_tv: false,
            fullscreen: false,
            ..base
        };
        assert!(tablet_inline.allows_overlay());
        assert!(!tablet_inline.allows_confirm_skip());

        let blocking_surfaces = [
            PlayerSurface::LockShield,
            PlayerSurface::Settings,
            PlayerSurface::Story,
            PlayerSurface::SleepTimer,
            PlayerSurface::Statistics,
            PlayerSurface::MoreTools,
            PlayerSurface::Drawer(FullscreenDrawerTab::Episodes),
            PlayerSurface::Drawer(FullscreenDrawerTab::Related),
            PlayerSurface::Drawer(FullscreenDrawerTab::Comments),
            PlayerSurface::Drawer(FullscreenDrawerTab::Danmaku),
            PlayerSurface::Menu {
                kind: Menu::Speed,
                parent: None,
            },
            PlayerSurface::Transcript { restore_full: true },
        ];
        for surface in blocking_surfaces {
            let blocked = SkipGate { surface, ..base };
            assert!(!blocked.allows_overlay(), "surface={surface:?}");
            assert!(!blocked.allows_confirm_skip(), "surface={surface:?}");
        }

        for blocked in [
            SkipGate {
                tool_focused: true,
                ..base
            },
            SkipGate {
                access_limited: true,
                ..base
            },
            SkipGate {
                scrubbing: true,
                ..base
            },
            SkipGate {
                has_error: true,
                ..base
            },
            SkipGate {
                in_pip: true,
                ..base
            },
            SkipGate {
                downloading: true,
                ..base
            },
            SkipGate {
                pending_seek: true,
                ..base
            },
        ] {
            assert!(!blocked.allows_overlay());
            assert!(!blocked.allows_confirm_skip());
        }
    }

    #[test]
    fn skip_button_label_matches_platform_and_input_mode() {
        let android_tv = policy_ctx(DeviceKind::AndroidTv, InputMode::DpadRemote, 960., 540.);
        let apple_tv = policy_ctx(DeviceKind::AppleTv, InputMode::SiriRemote, 1038., 584.);
        let tablet_kb = policy_ctx(
            DeviceKind::Handheld,
            InputMode::PointerKeyboard,
            1024.,
            768.,
        );
        let touch = policy_ctx(DeviceKind::Handheld, InputMode::Touch, 1024., 768.);

        assert_eq!(
            skip_button_label(android_tv, "跳过片头"),
            "按确认  跳过片头"
        );
        assert_eq!(skip_button_label(apple_tv, "跳过赞助"), "按确认  跳过赞助");
        assert!(!skip_button_label(apple_tv, "跳过片头").contains("按上键"));
        assert_eq!(skip_button_label(tablet_kb, "跳过片头"), "↑  跳过片头");
        assert_eq!(skip_button_label(touch, "跳过片头"), "跳过片头");
    }

    #[test]
    fn manual_candidate_covers_pgc_and_community_skip_and_mute_segments() -> Result<(), &'static str>
    {
        let mut prefs = Preferences {
            enabled: true,
            opening: Policy::Manual,
            ending: Policy::Manual,
            ..Preferences::default()
        };
        prefs.categories.insert(Category::Sponsor, Policy::Manual);
        prefs.categories.insert(Category::Jumpscare, Policy::Manual);

        let opening = Interval::new(10., 90.).ok_or("opening")?;
        let sponsor = Interval::new(120., 160.).ok_or("sponsor")?;
        let mute = Interval::new(200., 220.).ok_or("mute")?;
        let clips = Clips {
            pgc: vec![PgcSegment {
                kind: PgcKind::Opening,
                interval: opening,
            }],
            community: vec![
                CommunitySegment {
                    spec: SegmentSpec::new(Category::Sponsor, Action::Skip, [120., 160.])
                        .ok_or("sponsor spec")?,
                    uuid: Some("sponsor-1".into()),
                    description: None,
                },
                CommunitySegment {
                    spec: SegmentSpec::new(Category::Jumpscare, Action::Mute, [200., 220.])
                        .ok_or("mute spec")?,
                    uuid: Some("mute-1".into()),
                    description: None,
                },
            ],
        };

        let mut run = SegmentRun::default();
        assert_eq!(manual_candidate(&run, &clips, &prefs, 9.5, 300.), None);
        assert_eq!(
            manual_candidate(&run, &clips, &prefs, 12., 300.),
            Some(Manual {
                label: "片头",
                behavior: Behavior::Skip(opening),
            })
        );
        assert_eq!(manual_candidate(&run, &clips, &prefs, 89.2, 300.), None);
        assert_eq!(manual_candidate(&run, &clips, &prefs, 90., 300.), None);

        assert_eq!(
            manual_candidate(&run, &clips, &prefs, 125., 300.),
            Some(Manual {
                label: "赞助",
                behavior: Behavior::Skip(sponsor),
            })
        );

        assert_eq!(
            manual_candidate(&run, &clips, &prefs, 205., 300.),
            Some(Manual {
                label: "惊吓片段",
                behavior: Behavior::Mute(mute),
            })
        );
        run.manual_mute(mute);
        assert_eq!(manual_candidate(&run, &clips, &prefs, 205., 300.), None);
        Ok(())
    }

    #[test]
    fn draft_marks_adjusts_switches_category_and_validates_ranges() {
        let mut draft = Draft::at(30.0);
        assert_eq!(draft.category, Category::Sponsor);
        assert_eq!(draft.action, Action::Skip);
        assert_eq!(draft.start, "00:30");
        assert_eq!(draft.end, "00:30");
        assert!(draft.validate(120.0).is_err());

        draft.mark_end(45.5);
        assert_eq!(draft.end, "00:45.5");
        let spec = draft.validate(120.0).ok();
        assert_eq!(
            spec,
            SegmentSpec::new(Category::Sponsor, Action::Skip, [30.0, 45.5])
        );

        draft.adjust_start(-1.5, 120.0);
        draft.adjust_end(2.5, 120.0);
        assert_eq!(draft.start, "00:28.5");
        assert_eq!(draft.end, "00:48");

        draft.adjust_start(-100.0, 120.0);
        assert_eq!(draft.start, "00:00");
        draft.adjust_end(500.0, 120.0);
        assert_eq!(draft.end, "02:00");
        assert!(draft.validate(120.0).is_ok());

        draft.end = "02:05".into();
        assert!(draft.validate(120.0).is_err());
        draft.start = "not-a-time".into();
        assert!(draft.validate(120.0).is_err());
        draft.start = "00:50".into();
        draft.end = "00:40".into();
        assert!(draft.validate(120.0).is_err());

        draft.set_category(Category::Jumpscare);
        assert_eq!(draft.action, Action::Mute);
        draft.end = "00:55".into();
        assert_eq!(
            draft.validate(120.0).ok(),
            SegmentSpec::new(Category::Jumpscare, Action::Mute, [50.0, 55.0])
        );

        draft.set_category(Category::PoiHighlight);
        assert_eq!(draft.action, Action::Poi);
        assert_eq!(
            draft.validate(120.0).ok(),
            SegmentSpec::new(Category::PoiHighlight, Action::Poi, [50.0, 50.0])
        );

        draft.set_category(Category::ExclusiveAccess);
        assert_eq!(draft.action, Action::Full);
        assert_eq!(
            draft.validate(120.0).ok(),
            SegmentSpec::new(Category::ExclusiveAccess, Action::Full, [0.0, 0.0])
        );
    }

    #[test]
    fn preview_skip_seeks_before_start_cuts_at_start_and_stops_after_end() {
        let Some(spec) = SegmentSpec::new(Category::Sponsor, Action::Skip, [30.0, 45.0]) else {
            return;
        };
        let Some(mut preview) = Preview::from_spec(spec, 120.0) else {
            return;
        };
        assert_eq!(preview.start_position(), 28.0);
        assert_eq!(preview.tick(28.0, false), PreviewStep::None);
        assert_eq!(preview.tick(29.9, false), PreviewStep::None);
        assert_eq!(preview.tick(30.0, false), PreviewStep::Seek(45.0));
        assert_eq!(preview.tick(45.0, false), PreviewStep::None);
        assert_eq!(preview.tick(46.9, false), PreviewStep::None);
        assert_eq!(preview.tick(47.0, false), PreviewStep::Stop);
    }

    #[test]
    fn preview_mute_mutes_inside_range_and_stops_after_tail_or_end() {
        let Some(spec) = SegmentSpec::new(Category::Jumpscare, Action::Mute, [1.0, 4.0]) else {
            return;
        };
        let Some(mut preview) = Preview::from_spec(spec, 5.0) else {
            return;
        };
        assert_eq!(preview.start_position(), 0.0);
        assert_eq!(preview.tick(0.5, false), PreviewStep::Mute(false));
        assert_eq!(preview.tick(1.0, false), PreviewStep::Mute(true));
        assert_eq!(preview.tick(3.9, false), PreviewStep::Mute(true));
        assert_eq!(preview.tick(4.0, false), PreviewStep::Mute(false));
        assert_eq!(preview.tick(5.0, false), PreviewStep::Stop);
        assert_eq!(preview.tick(2.0, true), PreviewStep::Stop);
    }

    #[test]
    fn compatible_categories_match_action_and_exclude_current() {
        let skip_targets = compatible_categories(Category::Sponsor, Action::Skip);
        assert!(!skip_targets.contains(&Category::Sponsor));
        assert!(skip_targets.contains(&Category::Selfpromo));
        assert!(skip_targets.contains(&Category::Intro));
        assert!(!skip_targets.contains(&Category::Jumpscare));
        assert!(!skip_targets.contains(&Category::PoiHighlight));
        assert!(!skip_targets.contains(&Category::ExclusiveAccess));

        let mute_targets = compatible_categories(Category::Jumpscare, Action::Mute);
        assert!(!mute_targets.contains(&Category::Jumpscare));
        assert!(mute_targets.contains(&Category::Sponsor));
        assert!(!mute_targets.contains(&Category::Padding));

        assert!(compatible_categories(Category::PoiHighlight, Action::Poi).is_empty());
    }

    #[test]
    fn community_submission_is_available_on_phone_and_tablet_only() {
        let phone = policy_ctx(DeviceKind::Handheld, InputMode::Touch, 390., 844.);
        let tablet = policy_ctx(DeviceKind::Handheld, InputMode::Touch, 1024., 768.);
        let tv = policy_ctx(DeviceKind::AndroidTv, InputMode::DpadRemote, 960., 540.);

        assert!(supports_community_submission(phone, true));
        assert!(supports_community_submission(tablet, true));
        assert!(!supports_community_submission(phone, false));
        assert!(!supports_community_submission(tv, true));
    }
}
