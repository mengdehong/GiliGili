use ui_core::network::{Priority, ReadExecutor};
use std::num::NonZeroU64;

use gpui_kit::{Context, Div, Task, Window, div, prelude::*, rgb};

use app_core::{
    RequestError,
    interactive::{Action, Prompt, Scene},
    links::Bvid,
};

use ui_core::snapshot::Load;
use ui_core::playback::{PlaybackWindow, update_in_owner_window};
use ui_kit::ui;
use media_core::playback::{Phase, Start, Status};
use media_output::Command;

use super::{DetailView, PlaybackSession};

#[derive(Default)]
pub(super) enum InteractiveState {
    #[default]
    Inactive,
    Opening {
        _task: Task<()>,
    },
    Playing(Scene),
    Prompting {
        scene: Scene,
        prompt: Prompt,
    },
    LoadingChoice {
        scene: Scene,
        prompt: Prompt,
        _task: Task<()>,
    },
    ChoiceFailed {
        scene: Scene,
        prompt: Prompt,
        choice: usize,
        error: RequestError,
    },
}

#[derive(PartialEq, Eq)]
pub(super) struct PromptPresentation {
    question: usize,
    waiting: bool,
    remaining: Option<u64>,
}

impl InteractiveState {
    fn scene(&self) -> Option<&Scene> {
        match self {
            Self::Inactive | Self::Opening { .. } => None,
            Self::Playing(scene)
            | Self::Prompting { scene, .. }
            | Self::LoadingChoice { scene, .. }
            | Self::ChoiceFailed { scene, .. } => Some(scene),
        }
    }

    fn waiting(&self) -> bool {
        match self {
            Self::Inactive | Self::Playing(_) => false,
            Self::Opening { .. } | Self::LoadingChoice { .. } | Self::ChoiceFailed { .. } => true,
            Self::Prompting { prompt, .. } => prompt.waiting(),
        }
    }

    pub(super) fn presentation(&self, position: f64) -> Option<PromptPresentation> {
        let prompt = match self {
            Self::Inactive | Self::Opening { .. } | Self::Playing(_) => return None,
            Self::Prompting { prompt, .. }
            | Self::LoadingChoice { prompt, .. }
            | Self::ChoiceFailed { prompt, .. } => prompt,
        };
        Some(PromptPresentation {
            question: prompt.question,
            waiting: prompt.waiting(),
            remaining: prompt.remaining(position),
        })
    }

    pub(super) fn active_cid(&self) -> Option<NonZeroU64> {
        self.scene().map(Scene::cid)
    }

    pub(super) fn active_title(&self) -> Option<&str> {
        self.scene()?.title()
    }
}

impl DetailView {
    pub(super) fn play_interactive(
        &mut self,
        bvid: Bvid,
        cid: NonZeroU64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match std::mem::take(&mut self.interaction) {
            state @ (InteractiveState::Opening { .. } | InteractiveState::LoadingChoice { .. }) => {
                self.interaction = state;
                return;
            }
            InteractiveState::Playing(scene)
            | InteractiveState::Prompting { scene, .. }
            | InteractiveState::ChoiceFailed { scene, .. } => {
                let cid = scene.cid();
                self.interaction = InteractiveState::Playing(scene);
                self.play_media(bvid, cid, Start::default(), window, cx);
                return;
            }
            InteractiveState::Inactive => {}
        }
        let start = match &self.detail {
            Load::Ready(video) => video.start.as_ref().ok().and_then(|start| start.position.time()),
            Load::Loading | Load::Failed(_) => None,
        };
        window.focus(&self.focus, cx);
        let api = self.api.clone();
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        let mut owner = PlaybackWindow::new(window, cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Playback, async move {
                    Scene::open(api.interactive(), bvid, cid, identity.cookie(&api)?.as_ref())
                })
                .await;
            owner.reattach(cx).await;
            let _ = update_in_owner_window(&view, cx, |view, window, cx| match result {
                Ok(scene) => {
                    let bvid = scene.bvid().clone();
                    view.interaction = InteractiveState::Playing(scene);
                    view.play_media(bvid, cid, Start { position: start, paused: false }, window, cx);
                }
                Err(error) => {
                    view.interaction = InteractiveState::Inactive;
                    view.end_startup(media_core::playback::StartupStage::PlaybackFailed);
                    view.playback = PlaybackSession::failed(error);
                    cx.notify();
                }
            });
        });
        self.interaction = InteractiveState::Opening { _task: task };
        self.playback = PlaybackSession::Resolving {
            start: Start::default(),
            _task: Task::ready(()),
        };
        cx.notify();
    }

    pub(super) fn interaction_waiting(&self) -> bool {
        self.interaction.waiting()
    }

    pub(super) fn handle_interaction_status(
        &mut self,
        status: &Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.interaction.waiting() {
            return true;
        }
        if status.duration <= 0. || status.confirmed_position.is_none() {
            return false;
        }
        let ended = status.phase == Phase::Ended;
        let prompt = match std::mem::take(&mut self.interaction) {
            InteractiveState::Playing(scene) | InteractiveState::Prompting { scene, .. } => {
                match scene.prompt(status.position, status.duration, ended) {
                    Some(prompt) => {
                        self.interaction = InteractiveState::Prompting { scene, prompt };
                        prompt
                    }
                    None => {
                        self.interaction = InteractiveState::Playing(scene);
                        return false;
                    }
                }
            }
            state @ (InteractiveState::Inactive
            | InteractiveState::Opening { .. }
            | InteractiveState::LoadingChoice { .. }
            | InteractiveState::ChoiceFailed { .. }) => {
                self.interaction = state;
                return false;
            }
        };
        match prompt.action {
            Action::Automatic(index) => self.choose_interaction(prompt.question, index, window, cx),
            Action::Pause if !ended => self.pause_interaction(),
            Action::Pause | Action::Wait | Action::Countdown => {}
        }
        true
    }

    fn pause_interaction(&self) {
        if let Some(active) = self.playback.active() {
            active.player.send(Command::SetPaused(true));
        }
    }

    fn choose_interaction(
        &mut self,
        question: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (scene, prompt) = match std::mem::take(&mut self.interaction) {
            InteractiveState::Prompting { scene, prompt }
            | InteractiveState::ChoiceFailed { scene, prompt, .. }
                if prompt.question == question =>
            {
                (scene, prompt)
            }
            state => {
                self.interaction = state;
                return;
            }
        };
        let transition = match scene.choose(prompt, index) {
            Ok(next) => next,
            Err(error) => {
                self.interaction = InteractiveState::ChoiceFailed {
                    scene,
                    prompt,
                    choice: index,
                    error,
                };
                self.pause_interaction();
                cx.notify();
                return;
            }
        };
        self.pause_interaction();
        let api = self.api.clone();
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        let mut owner = PlaybackWindow::new(window, cx);
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Playback, async move {
                    transition.load(api.interactive(), identity.cookie(&api)?.as_ref())
                })
                .await;
            owner.reattach(cx).await;
            let _ = update_in_owner_window(&view, cx, |view, window, cx| match result {
                Ok(scene) => {
                    let bvid = scene.bvid().clone();
                    let cid = scene.cid();
                    view.interaction = InteractiveState::Playing(scene);
                    view.play_media(bvid, cid, Start::default(), window, cx);
                }
                Err(error) => {
                    if let InteractiveState::LoadingChoice { scene, prompt, .. } =
                        std::mem::take(&mut view.interaction)
                    {
                        view.interaction = InteractiveState::ChoiceFailed {
                            scene,
                            prompt,
                            choice: index,
                            error,
                        };
                    }
                    cx.notify();
                }
            });
        });
        self.interaction = InteractiveState::LoadingChoice { scene, prompt, _task: task };
        cx.notify();
    }

    pub(super) fn interaction_controls(&self, cx: &Context<Self>) -> Option<Div> {
        let wrap = div().absolute().left_3().right_3().bottom_3().flex().justify_center();
        let panel = div()
            .max_w_full()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_md()
            .p_3()
            .bg(rgb(self.palette.player().surface))
            .text_color(rgb(self.palette.player().ink));
        let (scene, prompt, failure) = match &self.interaction {
            InteractiveState::Inactive
            | InteractiveState::Opening { .. }
            | InteractiveState::Playing(_) => return None,
            InteractiveState::LoadingChoice { .. } => {
                return Some(wrap.child(panel.child("正在加载剧情分支…")));
            }
            InteractiveState::Prompting { scene, prompt } => (scene, *prompt, None),
            InteractiveState::ChoiceFailed { scene, prompt, choice, error } => {
                (scene, *prompt, Some((*choice, error)))
            }
        };

        let question_index = prompt.question;
        let title = scene.prompt_title(prompt);
        let countdown = self
            .playback
            .active()
            .filter(|_| failure.is_none())
            .and_then(|active| prompt.remaining(active.status.position))
            .map(|seconds| format!("剩余 {seconds} 秒"));
        let retry = failure.and_then(|(index, error)| error.can_retry().then_some(index));
        let choices = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(scene.buttons(prompt).map(|(index, choice)| {
                let label = choice.display_label(index);
                ui::button(("interactive-choice", index), &label, true).on_click(cx.listener(
                    move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.choose_interaction(question_index, index, window, cx);
                    },
                ))
            }))
            .children(retry.map(|index| {
                ui::button("interactive-retry", "重试", false).on_click(cx.listener(
                    move |view, _, window, cx| {
                        view.choose_interaction(question_index, index, window, cx);
                    },
                ))
            }));
        Some(
            wrap.child(
                panel
                    .child(div().text_sm().child(title.to_owned()))
                    .children(countdown.map(|text| div().text_sm().child(text)))
                    .children(failure.map(|(_, error)| {
                        div()
                            .text_sm()
                            .text_color(rgb(self.palette.player().muted))
                            .child(error.to_string())
                    }))
                    .child(choices),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_and_inactive_states_report_expected_waiting_and_presentation() {
        let inactive = InteractiveState::Inactive;
        assert!(!inactive.waiting());
        assert!(inactive.presentation(1.0).is_none());
        assert!(inactive.active_cid().is_none());
        assert!(inactive.active_title().is_none());

        let opening = InteractiveState::Opening { _task: Task::ready(()) };
        assert!(opening.waiting());
        assert!(opening.presentation(1.0).is_none());
        assert!(opening.active_cid().is_none());
    }
}
