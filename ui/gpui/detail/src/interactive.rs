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

use super::{DetailView, Playback};

#[derive(Default)]
pub(super) struct InteractiveState {
    current: Option<InteractiveNode>,
    request: Option<Task<()>>,
}

struct InteractiveNode {
    scene: Scene,
    prompt: Option<Prompt>,
    failure: Option<(usize, RequestError)>,
}

impl InteractiveNode {
    fn new(scene: Scene) -> Self {
        Self { scene, prompt: None, failure: None }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct PromptPresentation {
    question: usize,
    waiting: bool,
    remaining: Option<u64>,
}

impl InteractiveState {
    pub(super) fn presentation(&self, position: f64) -> Option<PromptPresentation> {
        let prompt = self.current.as_ref()?.prompt.as_ref()?;
        Some(PromptPresentation {
            question: prompt.question,
            waiting: prompt.waiting(),
            remaining: prompt.remaining(position),
        })
    }

    pub(super) fn active_cid(&self) -> Option<NonZeroU64> {
        self.current.as_ref().map(|current| current.scene.cid())
    }

    pub(super) fn active_title(&self) -> Option<&str> {
        self.current.as_ref()?.scene.title()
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
        if self.interaction.request.is_some() {
            return;
        }
        if let Some(current) = &mut self.interaction.current {
            let cid = current.scene.cid();
            current.prompt = None;
            current.failure = None;
            self.play_media(bvid, cid, Start::default(), window, cx);
            return;
        }
        let start = match &self.detail {
            Load::Ready(video) => video.start.as_ref().ok().and_then(|start| start.position.time()),
            _ => None,
        };
        self.playback = Playback::Resolving(Start::default());
        window.focus(&self.focus, cx);
        let api = self.api.clone();
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        let mut owner = PlaybackWindow::new(window, cx);
        self.interaction.request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Playback, async move {
                    Scene::open(api.interactive(), bvid, cid, identity.cookie(&api)?.as_ref())
                })
                .await;
            owner.reattach(cx).await;
            let _ = update_in_owner_window(&view, cx, |view, window, cx| {
                view.interaction.request = None;
                match result {
                    Ok(scene) => {
                        let bvid = scene.bvid().clone();
                        view.interaction.current = Some(InteractiveNode::new(scene));
                        view.play_media(bvid, cid, Start { position: start, paused: false }, window, cx);
                    }
                    Err(error) => {
                        view.end_startup(media_core::playback::StartupStage::PlaybackFailed);
                        view.playback = Playback::failed(error);
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn interaction_waiting(&self) -> bool {
        self.interaction.request.is_some()
            || self.interaction.current.as_ref().is_some_and(|current| {
                current.failure.is_some() || current.prompt.is_some_and(Prompt::waiting)
            })
    }

    pub(super) fn handle_interaction_status(
        &mut self,
        status: &Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.interaction_waiting() {
            return true;
        }
        let Some(current) = &mut self.interaction.current else {
            return false;
        };
        if status.duration <= 0. || status.confirmed_position.is_none() {
            return false;
        }
        let ended = status.phase == Phase::Ended;
        current.prompt = current.scene.prompt(status.position, status.duration, ended);
        let Some(prompt) = current.prompt else {
            return false;
        };
        match prompt.action {
            Action::Automatic(index) => self.choose_interaction(prompt.question, index, window, cx),
            Action::Pause if !ended => self.pause_interaction(),
            _ => {}
        }
        true
    }

    fn pause_interaction(&self) {
        if let Playback::Active { player, .. } = &self.playback {
            player.send(Command::SetPaused(true));
        }
    }

    fn choose_interaction(
        &mut self,
        question: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.interaction.request.is_some() {
            return;
        }
        let Some(current) = &mut self.interaction.current else {
            return;
        };
        let Some(prompt) = current.prompt.filter(|p| p.question == question) else {
            return;
        };
        let transition = match current.scene.choose(prompt, index) {
            Ok(next) => next,
            Err(error) => {
                current.failure = Some((index, error));
                self.pause_interaction();
                cx.notify();
                return;
            }
        };
        current.failure = None;
        self.pause_interaction();
        let api = self.api.clone();
        let identity = ui_core::feed::BrowseIdentity::playback(cx);
        let mut owner = PlaybackWindow::new(window, cx);
        self.interaction.request = Some(cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn_read(Priority::Playback, async move {
                    transition.load(api.interactive(), identity.cookie(&api)?.as_ref())
                })
                .await;
            owner.reattach(cx).await;
            let _ = update_in_owner_window(&view, cx, |view, window, cx| {
                view.interaction.request = None;
                match result {
                    Ok(scene) => {
                        let bvid = scene.bvid().clone();
                        let cid = scene.cid();
                        view.interaction.current = Some(InteractiveNode::new(scene));
                        view.play_media(bvid, cid, Start::default(), window, cx);
                    }
                    Err(error) => {
                        if let Some(current) = &mut view.interaction.current {
                            current.failure = Some((index, error));
                        }
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn interaction_controls(&self, cx: &Context<Self>) -> Option<Div> {
        let current = self.interaction.current.as_ref()?;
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
        if self.interaction.request.is_some() {
            return Some(wrap.child(panel.child("正在加载剧情分支…")));
        }

        let prompt = current.prompt?;
        let question_index = prompt.question;
        let title = current.scene.prompt_title(prompt);
        let countdown = match &self.playback {
            Playback::Active { status, .. } if current.failure.is_none() => prompt
                .remaining(status.position)
                .map(|seconds| format!("剩余 {seconds} 秒")),
            _ => None,
        };
        let retry = current
            .failure
            .as_ref()
            .and_then(|(index, failure)| failure.can_retry().then_some(*index));
        let choices = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(current.scene.buttons(prompt).map(|(index, choice)| {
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
                    .children(current.failure.as_ref().map(|(_, error)| {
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
