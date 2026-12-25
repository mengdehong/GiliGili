//! A story choice does not replace the detail page. Keep the old clip until
//! both the graph edge and the new playback source have been resolved.
mod panel;

use std::collections::VecDeque;

use super::*;
use app_core::interactive::{Action, Prompt};

const MAX_DECISIONS: usize = 8;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Question(Prompt),
    Finished,
}

impl Stage {
    fn action(self) -> Action {
        match self {
            Self::Question(prompt) => prompt.action,
            Self::Finished => Action::Wait,
        }
    }

    fn remaining(self, position: f64) -> Option<u64> {
        match self {
            Self::Question(prompt) => prompt.remaining(position),
            Self::Finished => None,
        }
    }
}

#[derive(Clone)]
struct Decision {
    clip: Clip,
    position: Duration,
    stage: Stage,
    selected: usize,
}

#[derive(Clone, Default)]
pub(super) struct Bookmark {
    trail: VecDeque<Decision>,
    prompt: Option<(Stage, usize)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Follow(usize),
    Previous,
    Replay,
    Restart,
}

#[derive(Clone, PartialEq, Eq)]
struct Row {
    pick: Pick,
    label: String,
}

#[derive(PartialEq)]
struct Panel {
    session: i64,
    stage: Stage,
    question: String,
    rows: Vec<Row>,
}

#[derive(Clone, PartialEq, Eq)]
enum PromptStatus {
    Active,
    Submitting,
    Failed(String),
}

#[derive(Clone, PartialEq)]
enum StoryState {
    Idle,
    RestoringPrompt {
        stage: Stage,
        selected: usize,
    },
    Prompt {
        panel: Arc<Panel>,
        focus: usize,
        remaining: Option<u64>,
        status: PromptStatus,
    },
}

impl StoryState {
    fn is_restoring(&self) -> bool {
        matches!(self, Self::RestoringPrompt { .. })
    }

    fn is_prompt(&self) -> bool {
        matches!(self, Self::Prompt { .. })
    }

    fn panel(&self) -> Option<Arc<Panel>> {
        match self {
            Self::Prompt { panel, .. } => Some(panel.clone()),
            Self::Idle | Self::RestoringPrompt { .. } => None,
        }
    }

    fn is_submitting(&self) -> bool {
        matches!(
            self,
            Self::Prompt {
                status: PromptStatus::Submitting,
                ..
            }
        )
    }

    fn error(&self) -> Option<&str> {
        match self {
            Self::Prompt {
                status: PromptStatus::Failed(message),
                ..
            } => Some(message.as_str()),
            Self::Idle
            | Self::RestoringPrompt { .. }
            | Self::Prompt {
                status: PromptStatus::Active | PromptStatus::Submitting,
                ..
            } => None,
        }
    }

    fn focus_index(&self) -> usize {
        match self {
            Self::Prompt { focus, .. } => *focus,
            Self::RestoringPrompt { selected, .. } => *selected,
            Self::Idle => 0,
        }
    }

    fn remaining(&self) -> Option<u64> {
        match self {
            Self::Prompt {
                remaining,
                status: PromptStatus::Active,
                ..
            } => *remaining,
            Self::Idle
            | Self::RestoringPrompt { .. }
            | Self::Prompt {
                status: PromptStatus::Submitting | PromptStatus::Failed(_),
                ..
            } => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Story {
    pub title: Signal<Option<String>>,
    trail: Stored<VecDeque<Decision>>,
    state: Signal<StoryState>,
    list: ElementRef,
    reveal: Task,
    automatic: Stored<u8>,
}

impl Story {
    pub fn new(previous: Option<&Bookmark>) -> Self {
        let initial = previous
            .and_then(|p| p.prompt)
            .map_or(StoryState::Idle, |(stage, selected)| {
                StoryState::RestoringPrompt { stage, selected }
            });
        Self {
            title: signal(None),
            trail: stored(previous.map(|p| p.trail.clone()).unwrap_or_default()),
            state: signal(initial),
            list: element_ref(),
            reveal: Task::new(),
            automatic: stored(0),
        }
    }

    pub fn restoring(self) -> bool {
        self.state.with_untracked(StoryState::is_restoring)
    }

    pub fn open(self) -> bool {
        self.state.with_untracked(StoryState::is_prompt)
    }

    pub fn close_panel(self) {
        self.state.update(|state| match state {
            StoryState::Prompt { .. } => *state = StoryState::Idle,
            StoryState::Idle | StoryState::RestoringPrompt { .. } => {}
        });
    }

    pub fn bookmark(self) -> Bookmark {
        Bookmark {
            trail: self.trail.get(),
            prompt: self.state.with_untracked(|state| match state {
                StoryState::Idle => None,
                StoryState::RestoringPrompt { stage, selected } => Some((*stage, *selected)),
                StoryState::Prompt { panel, focus, .. } => Some((panel.stage, *focus)),
            }),
        }
    }

    pub fn restart(self) {
        self.trail.with(VecDeque::clear);
        self.state.update(|state| match state {
            StoryState::RestoringPrompt { .. } => *state = StoryState::Idle,
            StoryState::Idle | StoryState::Prompt { .. } => {}
        });
        self.automatic.replace(0);
    }

    pub fn clear(self) {
        self.reveal.cancel();
        self.state.update(|state| match state {
            StoryState::Prompt { .. } => *state = StoryState::Idle,
            StoryState::Idle | StoryState::RestoringPrompt { .. } => {}
        });
        self.title.set(None);
    }

    fn record(self, decision: Decision) {
        self.trail.with(|trail| {
            if trail.len() == MAX_DECISIONS {
                trail.pop_front();
            }
            trail.push_back(decision);
        });
    }

    fn focus(self, index: usize) {
        self.state.update(|state| {
            if let StoryState::Prompt { focus, .. } = state {
                *focus = index;
            }
        });
        self.reveal.start(async move {
            next_frame().await;
            if self.open() {
                self.list
                    .scroll_to_index(index as u32, Percentage(0.45), px(0.), false);
            }
        });
    }
}

impl Player {
    pub(super) fn story_title(self, base: &str) -> String {
        self.story.title.with(|title| match title {
            Some(text) if text != base => format!("{text}  ·  {base}"),
            _ => base.to_owned(),
        })
    }

    pub(super) fn listen_for_story(self) {
        effect(move || {
            if lifecycle() != Lifecycle::Background && !self.shell.in_pip.get() {
                untracked(|| self.sync_story());
            }
        });
    }

    pub(super) fn sync_story(self) -> bool {
        if !self.detail.get().video.interactive || self.access.get_untracked().is_limited() {
            return false;
        }
        let story = self.story;
        let Some(session_id) = self.session_id() else {
            return true;
        };
        let Some(status) = self.with_native_untracked(|s| s.cloned()) else {
            return true;
        };
        if !status.output_ready()
            || !status.foreground
            || status.is_released()
            || status.id != session_id
            || self.shell.in_pip.get_untracked()
            || untracked(lifecycle) == Lifecycle::Background
            || self.has_error_untracked()
        {
            return true;
        }
        let current = story.state.get_untracked();
        if let StoryState::Prompt {
            panel,
            status: prompt_status,
            ..
        } = &current
            && (matches!(
                prompt_status,
                PromptStatus::Submitting | PromptStatus::Failed(_)
            ) || panel.stage.action() != Action::Countdown)
        {
            if status.playing {
                self.video.command("pause", Value::Null);
            }
            return true;
        }
        let clip = self.active_clip();
        let Some(scene) = clip.scene() else {
            return false;
        };
        let position = status.position_ms as f64 / 1000.;
        let ended = matches!(status.state, NativeState::Ended { .. });
        let restore = match &current {
            StoryState::RestoringPrompt { stage, selected } => {
                story.state.set(StoryState::Idle);
                Some((*stage, *selected))
            }
            StoryState::Idle | StoryState::Prompt { .. } => None,
        };
        let stage = restore.map(|p| p.0).or_else(|| {
            scene
                .prompt(position, status.duration_ms as f64 / 1000., ended)
                .map(Stage::Question)
                .or_else(|| (ended && !self.has_neighbor(true)).then_some(Stage::Finished))
        });
        let Some(stage) = stage else {
            if current.is_prompt() {
                if self.surface.get_untracked() == PlayerSurface::Story {
                    self.set_surface(PlayerSurface::None);
                } else {
                    story.close_panel();
                }
            }
            return false;
        };
        let remaining = stage.remaining(position);
        if let StoryState::Prompt { panel, .. } = &current
            && panel.session == status.id
            && panel.stage == stage
        {
            story.state.update(|state| {
                if let StoryState::Prompt {
                    remaining: current_remaining,
                    ..
                } = state
                {
                    *current_remaining = remaining;
                }
            });
            return true;
        }
        self.set_surface(PlayerSurface::Story);
        self.cancel_hold();
        self.end_sample();
        self.levels.clear();
        self.stall.cancel();
        self.tool.set(None);
        self.chrome.hide();
        let mut rows = Vec::new();
        let question = if let Stage::Question(prompt) = stage {
            rows.extend(scene.buttons(prompt).map(|(index, choice)| Row {
                pick: Pick::Follow(index),
                label: choice.display_label(index),
            }));
            scene.prompt_title(prompt)
        } else {
            "本段已结束"
        };
        if let Action::Automatic(index) = stage.action()
            && !rows.iter().any(|r| r.pick == Pick::Follow(index))
        {
            // Expose a way to retry a failed automatic edge, but never expose
            // its internal or hidden label.
            rows.push(Row {
                pick: Pick::Follow(index),
                label: "继续剧情".into(),
            });
        }
        let previous = story.trail.with(|t| !t.is_empty());
        if previous {
            rows.push(Row {
                pick: Pick::Previous,
                label: "返回上次选择".into(),
            });
        }
        rows.push(Row {
            pick: Pick::Replay,
            label: "重播本段".into(),
        });
        if previous || stage == Stage::Finished {
            rows.push(Row {
                pick: Pick::Restart,
                label: "从头开始".into(),
            });
        }
        let focus = restore
            .map_or(0, |(_, i)| i)
            .min(rows.len().saturating_sub(1));
        let panel = Arc::new(Panel {
            session: status.id,
            stage,
            question: question.into(),
            rows,
        });
        story.state.set(StoryState::Prompt {
            panel: panel.clone(),
            focus,
            remaining,
            status: PromptStatus::Active,
        });
        story.focus(focus);
        match stage.action() {
            Action::Automatic(index) => {
                // A malformed graph of immediate invisible edges must not
                // cause an unlimited burst of requests.
                if status.position_ms < 1000 && story.automatic.get() >= 12 {
                    self.video.command("pause", Value::Null);
                    story.state.update(|state| {
                        if let StoryState::Prompt { status, .. } = state {
                            *status = PromptStatus::Failed("连续跳转过多，请确认是否继续".into());
                        }
                    });
                } else {
                    let count = if status.position_ms < 1000 {
                        story.automatic.get() + 1
                    } else {
                        0
                    };
                    story.automatic.replace(count);
                    self.choose_story(&panel, Pick::Follow(index), true);
                }
            }
            Action::Pause if !ended => self.video.command("pause", Value::Null),
            _ => {}
        }
        true
    }

    pub(super) fn cancel_story_request(self) -> bool {
        if !self.story.state.with_untracked(StoryState::is_submitting) {
            return false;
        }
        self.request.cancel();
        let focus = self.story.state.with_untracked(StoryState::focus_index);
        self.story.state.update(|state| {
            if let StoryState::Prompt { status, .. } = state {
                *status = PromptStatus::Failed("已取消加载，可重新选择".into());
            }
        });
        self.story.focus(focus);
        true
    }

    fn choose_story(self, panel: &Panel, pick: Pick, automatic: bool) {
        let story = self.story;
        let valid = story.state.with_untracked(|state| match state {
            StoryState::Prompt {
                panel: current,
                status,
                ..
            } => {
                !matches!(status, PromptStatus::Submitting)
                    && self.session_id() == Some(panel.session)
                    && current.stage == panel.stage
            }
            StoryState::Idle | StoryState::RestoringPrompt { .. } => false,
        });
        if !valid {
            return;
        }
        if !automatic {
            story.automatic.replace(0);
        }
        let clip = self.active_clip();
        let prior = if pick == Pick::Previous {
            story.trail.with(|t| t.back().cloned())
        } else {
            None
        };
        let position = Duration::from_millis(self.position().saturating_sub(240));
        let stage = panel.stage;
        let selected = panel.rows.iter().position(|r| r.pick == pick).unwrap_or(0);
        let decision = Decision {
            clip: clip.clone(),
            stage,
            position,
            selected,
        };
        let origin = panel.session;
        let choices = self.choices();
        let streams = self
            .shell
            .preferences
            .with_untracked(|p| p.streams(&self.shell.codecs.get()));
        let detail = self.detail.get();
        story.state.update(|state| {
            if let StoryState::Prompt { status, .. } = state {
                *status = PromptStatus::Submitting;
            }
        });
        self.video.command("pause", Value::Null);
        let start = prior.as_ref().map_or(Duration::ZERO, |p| p.position);
        let target = prior.as_ref().map(|p| p.clip.clone());
        self.shell.load(
            self.request,
            Priority::Playback,
            move |app| {
                let next = match pick {
                    Pick::Follow(index) => {
                        let Stage::Question(prompt) = stage else {
                            return Err(RequestError::Unavailable("选项已失效。".into()));
                        };
                        clip.follow(app, prompt, index)?
                    }
                    Pick::Previous => {
                        target.ok_or_else(|| RequestError::Unavailable("没有上次选择。".into()))?
                    }
                    Pick::Replay => clip,
                    Pick::Restart => Clip::from(clip.number()),
                };
                let mut playback = Playback::open(app, &detail, next, streams, choices)?;
                let source = playback.source(start)?;
                if source.access.is_limited() {
                    return Err(RequestError::Unavailable("此剧情分支没有完整片源。".into()));
                }
                Ok((playback, source))
            },
            move |result| {
                if self.session_id() != Some(origin)
                    || !story.state.with_untracked(StoryState::is_submitting)
                {
                    return;
                }
                match result {
                    Ok((playback, source)) => {
                        match pick {
                            Pick::Follow(_) if !automatic => story.record(decision),
                            Pick::Previous => {
                                story.trail.with(VecDeque::pop_back);
                                if let Some(prior) = prior {
                                    story.state.set(StoryState::RestoringPrompt {
                                        stage: prior.stage,
                                        selected: prior.selected,
                                    });
                                }
                            }
                            Pick::Restart => story.restart(),
                            _ => {}
                        }
                        let clip = playback.clip().clone();
                        self.reset_media(clip.number());
                        let play =
                            pick != Pick::Previous && untracked(lifecycle) != Lifecycle::Background;
                        self.present_session(
                            clip,
                            Some(Rc::new(RefCell::new(playback))),
                            source,
                            play,
                        );
                    }
                    Err(error) => {
                        log::warn!("story: {}", error.diagnostic());
                        let text = describe(&error);
                        story.state.update(|state| {
                            if let StoryState::Prompt { status, .. } = state {
                                *status = PromptStatus::Failed(format!(
                                    "{}，可重新选择",
                                    text.trim_end_matches('。')
                                ));
                            }
                        });
                        story.focus(selected);
                    }
                }
            },
        );
    }

    pub(super) fn story_key(self, key: &str) -> bool {
        let story = self.story;
        match story.state.get_untracked() {
            StoryState::Idle => false,
            StoryState::RestoringPrompt { .. } => !self.has_error_untracked(),
            StoryState::Prompt {
                status: PromptStatus::Submitting,
                ..
            } => true,
            StoryState::Prompt {
                panel,
                focus: i,
                status,
                ..
            } => {
                let last = panel.rows.len().saturating_sub(1);
                match step_key(key, false) {
                    "up" | "left" => story.focus(i.saturating_sub(1)),
                    "down" | "right" => story.focus((i + 1).min(last)),
                    "pageUp" => story.focus(i.saturating_sub(4)),
                    "pageDown" => story.focus((i + 4).min(last)),
                    "ok" => {
                        if let Some(row) = panel.rows.get(i) {
                            self.choose_story(&panel, row.pick, false);
                        }
                    }
                    "toggle" | "play" | "pause"
                        if panel.stage.action() == Action::Countdown
                            && matches!(status, PromptStatus::Active) =>
                    {
                        self.video.command(key, Value::Null);
                    }
                    _ => {}
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_panel() -> Arc<Panel> {
        Arc::new(Panel {
            session: 9,
            stage: Stage::Finished,
            question: "本段已结束".into(),
            rows: vec![
                Row {
                    pick: Pick::Replay,
                    label: "重播本段".into(),
                },
                Row {
                    pick: Pick::Restart,
                    label: "从头开始".into(),
                },
            ],
        })
    }

    #[test]
    fn story_state_separates_idle_restoring_and_prompt_statuses() {
        let idle = StoryState::Idle;
        assert!(!idle.is_restoring());
        assert!(!idle.is_prompt());
        assert!(!idle.is_submitting());
        assert!(idle.panel().is_none());
        assert_eq!(idle.error(), None);

        let restoring = StoryState::RestoringPrompt {
            stage: Stage::Finished,
            selected: 1,
        };
        assert!(restoring.is_restoring());
        assert!(!restoring.is_prompt());
        assert_eq!(restoring.focus_index(), 1);
        assert!(restoring.panel().is_none());

        let panel = sample_panel();
        let active = StoryState::Prompt {
            panel: panel.clone(),
            focus: 0,
            remaining: Some(5),
            status: PromptStatus::Active,
        };
        assert!(active.is_prompt());
        assert!(!active.is_submitting());
        assert_eq!(active.remaining(), Some(5));
        assert_eq!(active.error(), None);

        let submitting = StoryState::Prompt {
            panel: panel.clone(),
            focus: 0,
            remaining: Some(5),
            status: PromptStatus::Submitting,
        };
        assert!(submitting.is_submitting());
        assert_eq!(submitting.remaining(), None);

        let failed = StoryState::Prompt {
            panel,
            focus: 1,
            remaining: Some(5),
            status: PromptStatus::Failed("加载失败".into()),
        };
        assert!(!failed.is_submitting());
        assert_eq!(failed.remaining(), None);
        assert_eq!(failed.error(), Some("加载失败"));
    }
}
