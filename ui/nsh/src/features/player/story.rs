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

#[derive(Clone, Copy)]
pub(super) struct Story {
    pub title: Signal<Option<String>>,
    trail: Stored<VecDeque<Decision>>,
    restore: Stored<Option<(Stage, usize)>>,
    panel: Signal<Option<Arc<Panel>>>,
    focus: Signal<usize>,
    remaining: Signal<Option<u64>>,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
    list: ElementRef,
    reveal: Task,
    automatic: Stored<u8>,
}

impl Story {
    pub fn new(previous: Option<&Bookmark>) -> Self {
        Self {
            title: signal(None),
            trail: stored(previous.map(|p| p.trail.clone()).unwrap_or_default()),
            restore: stored(previous.and_then(|p| p.prompt)),
            panel: signal(None),
            focus: signal(0),
            remaining: signal(None),
            busy: signal(false),
            error: signal(None),
            list: element_ref(),
            reveal: Task::new(),
            automatic: stored(0),
        }
    }

    pub fn restoring(self) -> bool {
        self.restore.with(|value| value.is_some())
    }

    pub fn open(self) -> bool {
        self.panel.with_untracked(Option::is_some)
    }

    pub fn close_panel(self) {
        self.panel.set(None);
    }

    pub fn bookmark(self) -> Bookmark {
        Bookmark {
            trail: self.trail.get(),
            prompt: self
                .panel
                .with_untracked(|p| p.as_ref().map(|p| (p.stage, self.focus.get_untracked()))),
        }
    }

    pub fn restart(self) {
        self.trail.with(VecDeque::clear);
        self.restore.replace(None);
        self.automatic.replace(0);
    }

    pub fn clear(self) {
        self.reveal.cancel();
        self.panel.set(None);
        self.title.set(None);
        self.remaining.set(None);
        self.busy.set(false);
        self.error.set(None);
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
        self.focus.set(index);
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
        let previous = story.panel.get_untracked();
        if story.busy.get_untracked()
            || story.error.with_untracked(Option::is_some)
            || previous
                .as_ref()
                .is_some_and(|p| p.stage.action() != Action::Countdown)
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
        let restore = story.restore.replace(None);
        let stage = restore.map(|p| p.0).or_else(|| {
            scene
                .prompt(position, status.duration_ms as f64 / 1000., ended)
                .map(Stage::Question)
                .or_else(|| (ended && !self.has_neighbor(true)).then_some(Stage::Finished))
        });
        let Some(stage) = stage else {
            if previous.is_some() {
                if self.surface.get_untracked() == PlayerSurface::Story {
                    self.set_surface(PlayerSurface::None);
                } else {
                    story.panel.set(None);
                }
            }
            return false;
        };
        story.remaining.set(stage.remaining(position));
        if previous
            .as_ref()
            .is_some_and(|p| p.session == status.id && p.stage == stage)
        {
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
        story.panel.set(Some(panel.clone()));
        story.focus(focus);
        match stage.action() {
            Action::Automatic(index) => {
                // A malformed graph of immediate invisible edges must not
                // cause an unlimited burst of requests.
                if status.position_ms < 1000 && story.automatic.get() >= 12 {
                    self.video.command("pause", Value::Null);
                    story.error.set(Some("连续跳转过多，请确认是否继续".into()));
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
        if !self.story.busy.get_untracked() {
            return false;
        }
        self.request.cancel();
        self.story.error.set(Some("已取消加载，可重新选择".into()));
        self.story.busy.set(false);
        self.story.focus(self.story.focus.get_untracked());
        true
    }

    fn choose_story(self, panel: &Panel, pick: Pick, automatic: bool) {
        let story = self.story;
        if story.busy.get_untracked()
            || self.session_id() != Some(panel.session)
            || !story
                .panel
                .with_untracked(|p| p.as_ref().is_some_and(|p| p.stage == panel.stage))
        {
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
        story.busy.set(true);
        story.error.set(None);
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
                if self.session_id() != Some(origin) || !story.busy.get_untracked() {
                    return;
                }
                match result {
                    Ok((playback, source)) => {
                        match pick {
                            Pick::Follow(_) if !automatic => story.record(decision),
                            Pick::Previous => {
                                story.trail.with(VecDeque::pop_back);
                                story.restore.replace(prior.map(|p| (p.stage, p.selected)));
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
                        story
                            .error
                            .set(Some(format!("{}，可重新选择", text.trim_end_matches('。'))));
                        story.busy.set(false);
                        story.focus(selected);
                    }
                }
            },
        );
    }

    pub(super) fn story_key(self, key: &str) -> bool {
        let story = self.story;
        let Some(panel) = story.panel.get_untracked() else {
            // While seeking back to a question, an early confirmation must
            // not unpause the old answer or move focus to the player tools.
            return story.restoring() && !self.has_error_untracked();
        };
        if story.busy.get_untracked() {
            return true;
        }
        let i = story.focus.get_untracked();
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
                    && story.error.get_untracked().is_none() =>
            {
                self.video.command(key, Value::Null);
            }
            _ => {}
        }
        true
    }
}
