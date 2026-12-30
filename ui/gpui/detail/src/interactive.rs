use ui_core::network::{Priority, ReadExecutor};
use std::num::NonZeroU64;

use gpui_kit::{
    Context, Div, ElementId, Task, Window,
    accesskit::Role,
    component::{
        Icon,
        button::{Button, ButtonCustomVariant, ButtonVariants},
    },
    div,
    prelude::*,
    px, rgb,
};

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

use super::{DetailView, PlaybackSession, PlayerLayout};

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
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let private = private || cx.global::<ui_core::incognito::Incognito>().is_enabled();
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
                self.play_media(
                    bvid,
                    cid,
                    Start::default(),
                    private || self.watch.is_private(),
                    window,
                    cx,
                );
                return;
            }
            InteractiveState::Inactive => {}
        }
        let start = match &self.detail {
            Load::Ready(video) => video.start.as_ref().ok().and_then(|start| start.position.time()),
            Load::Loading | Load::Failed(_) => None,
        };
        self.watch.begin_session(private);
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
                    let private = view.watch.is_private();
                    view.interaction = InteractiveState::Playing(scene);
                    view.play_media(
                        bvid,
                        cid,
                        Start { position: start, paused: false },
                        private,
                        window,
                        cx,
                    );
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
        self.playback = PlaybackSession::Resolving { start: Start::default(), _task: Task::ready(()) };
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
                self.interaction =
                    InteractiveState::ChoiceFailed { scene, prompt, choice: index, error };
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
                    let private = view.watch.is_private();
                    view.interaction = InteractiveState::Playing(scene);
                    view.play_media(bvid, cid, Start::default(), private, window, cx);
                }
                Err(error) => {
                    if let InteractiveState::LoadingChoice { scene, prompt, .. } =
                        std::mem::take(&mut view.interaction)
                    {
                        view.interaction =
                            InteractiveState::ChoiceFailed { scene, prompt, choice: index, error };
                    }
                    cx.notify();
                }
            });
        });
        self.interaction = InteractiveState::LoadingChoice { scene, prompt, _task: task };
        cx.notify();
    }

    pub(super) fn interaction_controls(
        &self,
        layout: PlayerLayout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if self.player_window.shows_placeholder() {
            return None;
        }
        let (scene, prompt, failure) = match &self.interaction {
            InteractiveState::Inactive
            | InteractiveState::Opening { .. }
            | InteractiveState::Playing(_) => return None,
            InteractiveState::LoadingChoice { scene, prompt, .. }
            | InteractiveState::Prompting { scene, prompt } => (scene, *prompt, None),
            InteractiveState::ChoiceFailed { scene, prompt, choice, error } => {
                (scene, *prompt, Some((*choice, error)))
            }
        };
        let loading = matches!(self.interaction, InteractiveState::LoadingChoice { .. });
        let expanded = matches!(layout, PlayerLayout::Expanded(_));
        let palette = if expanded {
            self.palette.player()
        } else {
            self.palette
        };
        let scale = ui::scale(window);
        let width = (layout.stage()[0] - layout.overlay_inset()) / scale;
        let narrow = width < 600.;
        let stacked = width < 460.;
        let title = if loading {
            "正在加载剧情分支…"
        } else {
            scene.prompt_title(prompt)
        };
        let countdown = self
            .playback
            .active()
            .filter(|_| !loading && failure.is_none())
            .and_then(|active| prompt.remaining(active.status.position))
            .map(|seconds| format!("剩余 {seconds} 秒"));
        let retry = failure.and_then(|(index, error)| error.can_retry().then_some(index));
        let note = countdown.or_else(|| failure.map(|(_, error)| error.to_string()));
        let heading = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(ui::rem(if narrow { 6. } else { 8. }))
            .when(!stacked, |heading| heading.flex_1())
            .when(loading, |heading| heading.min_h(ui::rem(30.)))
            .child(
                Icon::empty()
                    .path("iconoir/network.svg")
                    .flex_none()
                    .size(ui::rem(17.))
                    .text_color(rgb(palette.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(ui::rem(if narrow { 13. } else { 14. }))
                            .line_height(ui::rem(20.))
                            .font_weight(palette.title_weight())
                            .child(title.to_owned()),
                    )
                    .children(note.map(|text| {
                        div()
                            .text_size(ui::rem(12.))
                            .line_height(ui::rem(18.))
                            .font_features(ui::tabular_numbers())
                            .text_color(rgb(palette.muted))
                            .child(text)
                    })),
            );
        let button = |id: ElementId, label: String, index: usize| {
            Button::new(id)
                .custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(rgb(palette.ink).into())
                        .color(palette.accent_fill(0.52).into())
                        .hover_foreground(rgb(palette.selection_ink()).into())
                        .hover(palette.selection_fill().into())
                        .active(palette.accent_fill(0.18).into()),
                )
                .w_full()
                .min_w_0()
                .h_auto()
                .min_h(ui::rem(30.))
                .px(ui::rem(7.))
                .py(ui::rem(4.))
                .rounded(px(4. * scale))
                .border_1()
                .border_color(rgb(palette.ink).opacity(0.16))
                .bg(rgb(palette.surface).opacity(0.42))
                .accessibility_label(label.clone())
                .child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .text_center()
                        .text_size(ui::rem(13.))
                        .line_height(ui::rem(18.))
                        .child(label),
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    view.choose_interaction(prompt.question, index, window, cx);
                }))
        };
        let mut panel = div()
            .id("interactive-choices")
            .role(Role::Group)
            .aria_label("互动选择")
            .w_full()
            .flex()
            .when(stacked, |panel| panel.flex_col())
            .when(!stacked, |panel| panel.items_center())
            .gap(ui::rem(if narrow { 8. } else { 12. }))
            .px(ui::rem(if narrow { 10. } else { 12. }))
            .py(ui::rem(if narrow { 9. } else { 10. }))
            .rounded(ui::rem(6.))
            .border_1()
            .border_color(palette.accent_fill(0.17))
            .bg(palette.accent_fill(0.055))
            .text_color(rgb(palette.ink))
            .child(heading);
        if !loading {
            let count = scene.buttons(prompt).take(2).count() + usize::from(retry.is_some());
            let columns = if width < 290. || count < 2 { 1 } else { 2 };
            let choices = div()
                .grid()
                .grid_cols(columns)
                .gap(ui::rem(8.))
                .when(stacked, |choices| choices.w_full())
                .when(!stacked, |choices| {
                    choices.flex_none().w(ui::rem((width * 0.42).clamp(268., 328.)))
                })
                .children(scene.buttons(prompt).map(|(index, choice)| {
                    button(("interactive-choice", index).into(), choice.display_label(index), index)
                }))
                .children(retry.map(|index| button("interactive-retry".into(), "重试".into(), index)));
            panel = panel.child(choices);
        }
        Some(
            div()
                .w_full()
                .flex_none()
                .when(expanded, |strip| {
                    strip.pr(px(layout.overlay_inset())).bg(rgb(palette.background))
                })
                .child(panel),
        )
    }
}

pub(super) fn expanded_with_choices<E: IntoElement>(
    height: f32,
    choices: Div,
    stage: impl 'static + FnOnce(gpui::Size<gpui::Pixels>, &mut Window, &mut gpui::App) -> E,
) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(gpui::container_query(stage).flex_1().min_h_0())
        .child(
            choices
                .id("interactive-scroll")
                .max_h(px(height * 0.4))
                .overflow_y_scroll(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(debug_assertions)]
    #[test]
    fn expanded_choices_reserve_space_below_the_picture_when_resizing() {
        use gpui_kit::{TestAppContext, TestDispatcher, size};

        struct Host;
        impl Render for Host {
            fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let strip = div()
                    .flex_none()
                    .debug_selector(|| "choices".into())
                    .child(div().h(px(120.)));
                expanded_with_choices(window.viewport_size().height.into(), strip, |size, _, _| {
                    div().w(size.width).h(size.height).debug_selector(|| "picture".into())
                })
            }
        }

        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (_, cx) = app.add_window_view(|_, _| Host);
        for (width, height, visible) in [(900., 600., 120.), (380., 200., 80.)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let picture = cx.debug_bounds("picture").unwrap();
            let choices = cx.debug_bounds("choices").unwrap();
            assert_eq!(picture.size, size(px(width), px(height - visible)));
            assert_eq!(picture.bottom(), choices.top());
            assert_eq!(choices.bottom(), px(height));
        }
    }
}
