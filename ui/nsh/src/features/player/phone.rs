use super::*;
use crate::kit::player_chrome::{HudAction, hud_chip, hud_icon_button, hud_switch};
use crate::policy::UiContext;

#[derive(Clone, Copy)]
struct Slide {
    value: Signal<f32>,
    task: Task,
}

impl Slide {
    fn new(value: f32) -> Self {
        Self {
            value: signal(value),
            task: Task::new(),
        }
    }

    fn jump(self, value: f32) {
        self.task.cancel();
        self.value.set(value);
    }

    fn settle(self, end: f32) {
        let start = self.value.get_untracked();
        if reduce_motion() || start == end {
            self.jump(end);
            return;
        }
        self.task.start(async move {
            let at = next_frame().await;
            loop {
                let t = next_frame().await.duration_since(at).as_secs_f32() / 0.18;
                if t >= 1. {
                    self.value.set(end);
                    break;
                }
                self.value.set(end + (start - end) * (1. - t).powi(3));
            }
        });
    }
}

#[derive(Clone, Copy)]
pub(super) struct Portrait {
    details: Slide,
    controls: Slide,
    open: Stored<bool>,
}

impl Portrait {
    pub(super) fn new() -> Self {
        Self {
            details: Slide::new(0.),
            controls: Slide::new(1.),
            open: stored(false),
        }
    }
}

fn insets(ctx: UiContext, height: f32, aspect: f32, controls: f32, details: f32) -> (f32, f32) {
    let safe = ctx.safe_area;
    let row = tokens::MIN_TOUCH_TARGET;
    let above = safe.top + row;
    let below = safe.bottom + 2. * row;
    let spare = ctx.viewport.height.0 - ctx.viewport.width.0 / aspect;
    let amount = if spare >= above + below { 1. } else { controls };
    let top = above * amount * (1. - details) + safe.top * details;
    let bottom = below * amount * (1. - details);
    let scale = ((height - 1.).max(0.) / (top + bottom).max(1.)).min(1.);
    (top * scale, bottom * scale)
}

impl Player {
    pub(in crate::features) fn portrait_fullscreen(self) -> bool {
        self.is_fullscreen()
            && !self.shell.in_pip.get()
            && self.shell.policy().portrait_player(self.inline_aspect())
    }

    pub(in crate::features) fn detail_fraction(self) -> f32 {
        if self.portrait_fullscreen() {
            self.portrait.details.value.get()
        } else {
            0.
        }
    }

    pub(in crate::features) fn show_details(self, open: bool) {
        self.portrait.open.replace(open);
        self.portrait.details.settle(if open { 1. } else { 0. });
        if !open {
            self.reveal();
        }
    }

    pub(in crate::features) fn drag_details(self, start: f32, dy: f32) {
        let distance = self.shell.policy_untracked().viewport.height.0 * 0.55;
        self.portrait
            .details
            .jump((start - dy / distance.max(1.)).clamp(0., 1.));
    }

    pub(in crate::features) fn finish_details(self, cancelled: bool) {
        let open = self.portrait.open.get();
        let progress = self.portrait.details.value.get_untracked();
        self.show_details(if cancelled {
            open
        } else if open {
            progress > 0.8
        } else {
            progress > 0.2
        });
    }

    pub(super) fn video_insets(self, height: Signal<f32>) -> Memo<(f32, f32)> {
        let portrait = self.portrait;
        let visible = computed(move || self.chrome.is_visible() || self.has_error());
        effect(move || {
            let active = self.portrait_fullscreen();
            let shown = visible.get();
            if !active || self.is_locked() || self.drawer_tab().is_some() || self.reading() {
                portrait.open.replace(false);
                portrait.details.jump(0.);
                portrait.controls.jump(if shown { 1. } else { 0. });
            } else {
                portrait.controls.settle(if shown { 1. } else { 0. });
            }
        });
        computed(move || self.portrait_insets(height.get()))
    }

    pub(super) fn portrait_insets(self, height: f32) -> (f32, f32) {
        if !self.portrait_fullscreen()
            || self.is_locked()
            || self.drawer_tab().is_some()
            || self.reading()
        {
            return (0., 0.);
        }
        insets(
            self.shell.policy(),
            height,
            self.inline_aspect(),
            self.portrait.controls.value.get(),
            self.portrait.details.value.get(),
        )
    }

    pub(super) fn phone(
        self,
        height: Signal<f32>,
        reactions: impl Fn() -> View + Copy + 'static,
    ) -> View {
        self.chrome_touch(height, move || {
            if self.portrait_fullscreen() {
                return self.portrait_bars(reactions());
            }
            let bar = self.layout();
            let ctx = self.shell.ui_ctx;
            let row = self.transport_row(bar);
            [
                self.touch_top_bar(
                    bar,
                    when(
                        move || bar.get().visible(Tool::DanmakuList),
                        move || {
                            hud_chip(
                                ctx,
                                "弹幕列表",
                                move || self.tool.get() == Some(Tool::DanmakuList),
                                move || self.drawer_tab() == Some(FullscreenDrawerTab::Danmaku),
                                move || self.hud_press(Tool::DanmakuList),
                            )
                            .test_id("player-drawer-danmaku")
                        },
                    ),
                ),
                self.bottom_panel(self.playback_actions(row, bar)),
            ]
        })
    }

    fn portrait_bars(self, reactions: View) -> [View; 2] {
        let ctx = self.shell.ui_ctx;
        let row = tokens::MIN_TOUCH_TARGET;
        let strip = move || {
            view()
                .flex_row()
                .items_center()
                .h(px(row))
                .w_full()
                .pl(move || px(ctx.get().safe_area.left + tokens::space::SM))
                .pr(move || px(ctx.get().safe_area.right + tokens::space::SM))
        };
        let top = strip()
            .absolute()
            .top(move || px(ctx.get().safe_area.top))
            .child(
                hud_icon_button(
                    ctx,
                    BACK,
                    "退出全屏",
                    move || self.hud_focused(Tool::Fullscreen),
                    || false,
                    move || self.hud_press(Tool::Fullscreen),
                )
                .test_id("player-exit-fullscreen"),
            )
            .child(
                view()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .justify_center()
                    .role(AccessibilityRole::Button)
                    .label("展开详情")
                    .on_press(move || self.show_details(true))
                    .child(
                        text(move || self.display_title())
                            .number_of_lines(1)
                            .text_size(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(tokens::player::INK)),
                    ),
            )
            .child(self.access_badge())
            .child(self.shell.sleep.badge(ctx))
            .child(self.sound_button())
            .child(self.more_button());
        let enabled = move || self.danmaku.get().enabled();
        let bottom = view()
            .absolute()
            .left_0()
            .right_0()
            .bottom(move || px(ctx.get().safe_area.bottom))
            .test_id("player-bottom-bar")
            .on_layout(move |bounds: &Bounds<Points>| {
                self.controls_height
                    .set(bounds.size.height.0 + ctx.get_untracked().safe_area.bottom);
            })
            .child(
                strip()
                    .child(self.play_button())
                    .child(self.playback_time())
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px(px(8.))
                            .child(self.progress_bar().pb(px((row - 3.) / 2.))),
                    )
                    .child(
                        hud_chip(
                            ctx,
                            move || format!("{}×", self.speed.get()),
                            move || self.hud_focused(Tool::Rate),
                            || false,
                            move || self.hud_press(Tool::Rate),
                        )
                        .element_ref(&self.triggers.anchor(Tool::Rate))
                        .test_id("player-rate"),
                    ),
            )
            .child(
                strip()
                    .child(reactions)
                    .children(self.compose.get().map(|open| {
                        view()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .justify_center()
                            .role(AccessibilityRole::Button)
                            .label("发送弹幕")
                            .test_id("player-compose")
                            .on_press(move || open())
                            .child(
                                view()
                                    .rounded(px(tokens::radius::MD))
                                    .bg(rgb(tokens::player::INK).opacity(0.12))
                                    .px(px(10.))
                                    .h(px(32.))
                                    .justify_center()
                                    .child(
                                        text("发个弹幕…")
                                            .text_size(px(13.))
                                            .number_of_lines(1)
                                            .text_color(rgb(tokens::player::INK).opacity(0.76)),
                                    ),
                            )
                    }))
                    .child(
                        hud_switch(
                            ctx,
                            move || HudAction::danmaku(enabled()),
                            move || self.hud_focused(Tool::Danmaku),
                            enabled,
                            move || self.hud_press(Tool::Danmaku),
                        )
                        .test_id("player-danmaku")
                        .on_long_press(move || self.show_menu(Menu::Comments(None))),
                    ),
            );
        [top, bottom]
    }
}
