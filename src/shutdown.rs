use std::time::{Duration, Instant};

use gpui_kit::{
    App, Context, Entity, EventEmitter, FontWeight, Task, Window, base::input::InputState,
    component::input::Input, div, prelude::*, px, rgb,
};

use crate::ui::{self, Palette};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pause,
    Quit,
}

pub struct Expired {
    pub action: Action,
    pub wait: bool,
}

enum State {
    Idle,
    Counting {
        deadline: Instant,
        vod: bool,
        _task: Task<()>,
    },
    Waiting(Action),
}

pub struct Timer {
    state: State,
    action: Action,
    wait: bool,
    live: bool,
    palette: Palette,
    custom: Entity<InputState>,
    error: Option<&'static str>,
}

impl EventEmitter<Expired> for Timer {}

pub fn init(window: &mut Window, cx: &mut App) -> Entity<Timer> {
    cx.new(|cx| Timer {
        state: State::Idle,
        action: Action::Pause,
        wait: false,
        live: false,
        palette: Palette::LIGHT,
        custom: cx.new(|cx| InputState::new(window, cx).placeholder("例如 20 或 00:20:00")),
        error: None,
    })
}

impl Timer {
    pub fn set_layout(&mut self, palette: Palette, live: bool, cx: &mut Context<Self>) {
        self.palette = palette;
        self.live = live;
        cx.notify();
    }

    pub fn finish_waiting(&mut self, cx: &mut Context<Self>) -> bool {
        let State::Waiting(action) = self.state else {
            return false;
        };
        self.state = State::Idle;
        if action == Action::Quit {
            cx.defer(|cx| cx.quit());
        }
        cx.notify();
        true
    }

    pub fn wait_for_end(&mut self, action: Action, cx: &mut Context<Self>) {
        self.state = State::Waiting(action);
        cx.notify();
    }

    pub fn label(&self) -> String {
        match self.state {
            State::Idle => "定时关闭".into(),
            State::Counting { deadline, .. } => {
                let left = deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs_f64()
                    .ceil() as u64;
                format!(
                    "定时 {:02}:{:02}:{:02}",
                    left / 3600,
                    left % 3600 / 60,
                    left % 60
                )
            }
            State::Waiting(_) => "等待本集结束".into(),
        }
    }

    fn start(&mut self, duration: Duration, cx: &mut Context<Self>) {
        let deadline = Instant::now() + duration;
        let task = cx.spawn(async move |entity, cx| {
            loop {
                let now = Instant::now();
                if now < deadline {
                    cx.background_executor()
                        .timer((deadline - now).min(Duration::from_secs(1)))
                        .await;
                }
                let counting = entity.update(cx, |timer, cx| {
                    let State::Counting { deadline, vod, .. } = timer.state else {
                        return false;
                    };
                    let counting = Instant::now() < deadline;
                    if !counting {
                        let event = Expired {
                            action: timer.action,
                            wait: vod && timer.wait,
                        };
                        timer.state = State::Idle;
                        cx.emit(event);
                    }
                    cx.notify();
                    counting
                });
                if !counting.unwrap_or(false) {
                    break;
                }
            }
        });
        self.state = State::Counting {
            deadline,
            vod: !self.live,
            _task: task,
        };
        self.error = None;
        cx.notify();
    }

    fn start_custom(&mut self, cx: &mut Context<Self>) {
        let value = self.custom.read(cx).value();
        if let Some(duration) = custom_duration(value.trim()) {
            self.start(duration, cx);
        } else {
            self.error = Some("请输入分钟数或 HH:MM:SS，时长须大于零且不超过 24 小时。");
            cx.notify();
        }
    }
}

impl Render for Timer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(palette.surface))
            .text_color(rgb(palette.ink))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(self.label()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(
                        [(Action::Pause, "暂停播放"), (Action::Quit, "关闭应用")].map(
                            |(action, label)| {
                                ui::button(palette, label, label, self.action == action).on_click(
                                    cx.listener(move |timer, _, _, cx| {
                                        timer.action = action;
                                        if let State::Waiting(current) = &mut timer.state {
                                            *current = action;
                                        }
                                        cx.notify();
                                    }),
                                )
                            },
                        ),
                    )
                    .when(!self.live, |row| {
                        row.child(
                            ui::button(palette, "sleep-finish", "等当前视频播完", self.wait)
                                .on_click(cx.listener(|timer, _, _, cx| {
                                    timer.wait = !timer.wait;
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children([15_u64, 30, 45, 60].map(|minutes| {
                        ui::button(
                            palette,
                            ("sleep-preset", minutes),
                            &format!("{minutes} 分钟"),
                            false,
                        )
                        .on_click(cx.listener(move |timer, _, _, cx| {
                            timer.start(Duration::from_secs(minutes * 60), cx);
                        }))
                    }))
                    .when(!matches!(self.state, State::Idle), |row| {
                        row.child(
                            ui::button(palette, "sleep-cancel", "取消计时", false).on_click(
                                cx.listener(|timer, _, _, cx| {
                                    timer.state = State::Idle;
                                    timer.error = None;
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .w(px(195.))
                            .child(Input::new(&self.custom).accessibility_id("sleep-duration")),
                    )
                    .child(
                        ui::button(palette, "sleep-start-custom", "开始自定义计时", false)
                            .on_click(cx.listener(|timer, _, _, cx| timer.start_custom(cx))),
                    ),
            )
            .children(
                self.error
                    .map(|error| div().text_sm().text_color(rgb(palette.accent)).child(error)),
            )
    }
}

fn custom_duration(value: &str) -> Option<Duration> {
    let mut parts = value.split(':').map(str::parse::<u64>);
    let first = parts.next()?.ok()?;
    let seconds = match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => first.checked_mul(60)?,
        (Some(Ok(minutes)), Some(Ok(seconds)), None) if minutes < 60 && seconds < 60 => first
            .checked_mul(3600)?
            .checked_add(minutes * 60 + seconds)?,
        _ => return None,
    };
    (1..=24 * 3600)
        .contains(&seconds)
        .then_some(Duration::from_secs(seconds))
}
